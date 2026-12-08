#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SetupApprovals {
    EveryAction,
    ChangesAndCommands,
    ReadOnlyAutomatic,
}

pub const RUNG_EVERY_ACTION: &str = "every_action";
pub const RUNG_WRITES: &str = "writes";
pub const RUNG_LEAVES_WORKSPACE: &str = "leaves_workspace";
pub const RUNG_NETWORK_ONLY: &str = "network_only";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ApprovalRung {
    /// Every tool call parks, reads included.
    EveryAction,
    /// A side-effecting tool and anything that reaches a third party park; a
    /// read inside the workspace runs.
    Writes,
    /// Anything that leaves the workspace parks: a third party, a path
    /// outside the workspace, or a shell. A write inside the workspace runs.
    LeavesWorkspace,
    /// Only what reaches a third party parks; every local tool runs.
    NetworkOnly,
}

impl ApprovalRung {
    pub const LADDER: [ApprovalRung; 4] = [
        ApprovalRung::EveryAction,
        ApprovalRung::Writes,
        ApprovalRung::LeavesWorkspace,
        ApprovalRung::NetworkOnly,
    ];

    pub fn wire(self) -> &'static str {
        match self {
            ApprovalRung::EveryAction => RUNG_EVERY_ACTION,
            ApprovalRung::Writes => RUNG_WRITES,
            ApprovalRung::LeavesWorkspace => RUNG_LEAVES_WORKSPACE,
            ApprovalRung::NetworkOnly => RUNG_NETWORK_ONLY,
        }
    }

    pub fn from_wire(wire: &str) -> Option<Self> {
        let wire = wire.trim();
        ApprovalRung::LADDER
            .into_iter()
            .find(|rung| rung.wire() == wire)
    }
}

impl SetupApprovals {
    pub const ALL: [SetupApprovals; 3] = [
        SetupApprovals::EveryAction,
        SetupApprovals::ChangesAndCommands,
        SetupApprovals::ReadOnlyAutomatic,
    ];

    pub fn stored(self) -> &'static str {
        match self {
            SetupApprovals::EveryAction => "everyAction",
            SetupApprovals::ChangesAndCommands => "changesAndCommands",
            SetupApprovals::ReadOnlyAutomatic => "readOnlyAutomatic",
        }
    }

    pub fn rung(self) -> &'static str {
        match self {
            SetupApprovals::EveryAction => RUNG_EVERY_ACTION,
            SetupApprovals::ChangesAndCommands => RUNG_WRITES,
            SetupApprovals::ReadOnlyAutomatic => RUNG_LEAVES_WORKSPACE,
        }
    }
}

#[uniffi::export]
pub fn approval_rung_wire(rung: ApprovalRung) -> String {
    rung.wire().to_string()
}

#[uniffi::export]
pub fn approval_rung_from_wire(wire: String) -> Option<ApprovalRung> {
    ApprovalRung::from_wire(&wire)
}

#[uniffi::export]
pub fn approval_rung_ladder() -> Vec<ApprovalRung> {
    ApprovalRung::LADDER.to_vec()
}

#[uniffi::export]
pub fn setup_approvals_recommended() -> SetupApprovals {
    SetupApprovals::ChangesAndCommands
}

#[uniffi::export]
pub fn setup_approvals_stored(choice: SetupApprovals) -> String {
    choice.stored().to_string()
}

#[uniffi::export]
pub fn setup_approvals_from_stored(stored: Option<String>) -> SetupApprovals {
    stored
        .and_then(|value| {
            SetupApprovals::ALL
                .into_iter()
                .find(|choice| choice.stored() == value.trim())
        })
        .unwrap_or_else(setup_approvals_recommended)
}

#[uniffi::export]
pub fn setup_approvals_starting_rung(choice: SetupApprovals) -> String {
    choice.rung().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LADDER: [&str; 4] = ["every_action", "writes", "leaves_workspace", "network_only"];

    #[test]
    fn the_recommended_choice_is_changes_and_commands() {
        assert_eq!(
            setup_approvals_recommended(),
            SetupApprovals::ChangesAndCommands
        );
    }

    #[test]
    fn approving_every_action_starts_on_the_strictest_rung() {
        assert_eq!(
            setup_approvals_starting_rung(SetupApprovals::EveryAction),
            "every_action"
        );
    }

    #[test]
    fn approving_changes_and_commands_lets_reads_run_and_asks_for_the_rest() {
        assert_eq!(
            setup_approvals_starting_rung(SetupApprovals::ChangesAndCommands),
            "writes"
        );
    }

    #[test]
    fn working_inside_the_workspace_asks_only_when_a_call_leaves_it() {
        assert_eq!(
            setup_approvals_starting_rung(SetupApprovals::ReadOnlyAutomatic),
            "leaves_workspace"
        );
    }

    #[test]
    fn no_choice_starts_a_session_looser_than_its_words() {
        let words = [
            (
                SetupApprovals::EveryAction,
                "Every tool call parks and waits, including reading a file.",
                "every_action",
            ),
            (
                SetupApprovals::ChangesAndCommands,
                "Reading is automatic. Writing a file or running a command waits for you.",
                "writes",
            ),
            (
                SetupApprovals::ReadOnlyAutomatic,
                "Reading and editing inside the workspace run on their own. A command, or anything that leaves the workspace, asks first.",
                "leaves_workspace",
            ),
        ];
        for (choice, said, rung) in words {
            assert_eq!(choice.rung(), rung, "{choice:?} says: {said}");
        }
    }

    #[test]
    fn each_choice_starts_looser_than_the_one_before_it() {
        let position = |choice: SetupApprovals| {
            LADDER
                .iter()
                .position(|rung| *rung == choice.rung())
                .expect("a rung the server knows")
        };
        for pair in SetupApprovals::ALL.windows(2) {
            assert!(position(pair[0]) < position(pair[1]), "{pair:?}");
        }
    }

    #[test]
    fn every_starting_rung_is_one_the_server_knows() {
        for choice in SetupApprovals::ALL {
            assert!(LADDER.contains(&choice.rung()), "{choice:?}");
        }
    }

    #[test]
    fn the_stored_spellings_are_the_ones_apple_already_wrote() {
        assert_eq!(SetupApprovals::EveryAction.stored(), "everyAction");
        assert_eq!(
            SetupApprovals::ChangesAndCommands.stored(),
            "changesAndCommands"
        );
        assert_eq!(
            SetupApprovals::ReadOnlyAutomatic.stored(),
            "readOnlyAutomatic"
        );
    }

    #[test]
    fn a_stored_choice_round_trips() {
        for choice in SetupApprovals::ALL {
            assert_eq!(
                setup_approvals_from_stored(Some(setup_approvals_stored(choice))),
                choice
            );
        }
    }

    #[test]
    fn nothing_stored_or_an_unknown_value_reads_as_the_recommended_choice() {
        assert_eq!(
            setup_approvals_from_stored(None),
            SetupApprovals::ChangesAndCommands
        );
        assert_eq!(
            setup_approvals_from_stored(Some("aFutureChoice".into())),
            SetupApprovals::ChangesAndCommands
        );
    }

    #[test]
    fn the_rung_enum_names_the_whole_ladder_in_order() {
        assert_eq!(ApprovalRung::LADDER.map(|rung| rung.wire()), LADDER);
    }

    #[test]
    fn a_rung_round_trips_through_its_wire() {
        for rung in ApprovalRung::LADDER {
            assert_eq!(ApprovalRung::from_wire(rung.wire()), Some(rung));
        }
        assert_eq!(
            ApprovalRung::from_wire(" writes "),
            Some(ApprovalRung::Writes),
            "the wire parse trims"
        );
        assert_eq!(ApprovalRung::from_wire("a_future_rung"), None);
    }

    #[test]
    fn every_setup_preset_starts_on_a_rung_the_enum_names() {
        for choice in SetupApprovals::ALL {
            assert!(
                ApprovalRung::from_wire(choice.rung()).is_some(),
                "{choice:?} starts on a rung the ladder knows"
            );
        }
    }
}
