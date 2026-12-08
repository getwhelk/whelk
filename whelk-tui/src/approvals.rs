pub use whelk_core::approvals::SetupApprovals as Approvals;

pub const APPROVAL_POLICY_KEY: &str = "approvalPolicy";

pub fn recommended() -> Approvals {
    whelk_core::approvals::setup_approvals_recommended()
}

pub fn stored(choice: Approvals) -> String {
    whelk_core::approvals::setup_approvals_stored(choice)
}

pub fn starting_rung(stored: Option<String>) -> usize {
    let rung = whelk_core::approvals::setup_approvals_starting_rung(
        whelk_core::approvals::setup_approvals_from_stored(stored),
    );
    whelk_server_client::APPROVAL_RUNGS
        .iter()
        .position(|known| *known == rung)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recommended_default_is_file_changes_and_commands() {
        assert_eq!(recommended(), Approvals::ChangesAndCommands);
    }

    #[test]
    fn the_choice_is_saved_in_the_spelling_every_client_reads() {
        assert_eq!(APPROVAL_POLICY_KEY, "approvalPolicy");
        assert_eq!(stored(Approvals::EveryAction), "everyAction");
        assert_eq!(stored(Approvals::ChangesAndCommands), "changesAndCommands");
        assert_eq!(stored(Approvals::ReadOnlyAutomatic), "readOnlyAutomatic");
    }

    #[test]
    fn each_saved_choice_starts_the_arm_form_on_its_rung() {
        let start = |stored: Option<&str>| {
            whelk_server_client::APPROVAL_RUNGS[starting_rung(stored.map(String::from))]
        };
        assert_eq!(start(Some("everyAction")), "every_action");
        assert_eq!(start(Some("changesAndCommands")), "writes");
        assert_eq!(start(Some("readOnlyAutomatic")), "leaves_workspace");
        assert_eq!(start(None), "writes");
        assert_eq!(start(Some("aFutureChoice")), "writes");
    }
}
