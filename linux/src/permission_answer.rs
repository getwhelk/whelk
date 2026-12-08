use whelk_core::event::PermissionOption;

#[derive(Default)]
pub struct PermissionAnswer {
    committed: Option<PermissionOption>,
}

impl PermissionAnswer {
    pub fn new() -> Self {
        Self { committed: None }
    }

    pub fn commit(&mut self, option: PermissionOption) -> bool {
        if self.committed.is_some() {
            return false;
        }
        self.committed = Some(option);
        true
    }

    pub fn restore(&mut self) {
        self.committed = None;
    }

    pub fn committed(&self) -> Option<&PermissionOption> {
        self.committed.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::{PermissionOptionId, PermissionOptionKind};

    fn option(id: &str, kind: PermissionOptionKind) -> PermissionOption {
        PermissionOption {
            id: PermissionOptionId(id.to_string()),
            label: id.to_string(),
            kind,
        }
    }

    #[test]
    fn a_tap_commits_the_chosen_option_at_once() {
        let mut answer = PermissionAnswer::new();
        assert!(answer.committed().is_none());

        let allow = option("allow", PermissionOptionKind::Allow);
        assert!(answer.commit(allow.clone()));

        assert_eq!(answer.committed(), Some(&allow));
    }

    #[test]
    fn a_second_tap_is_blocked_while_the_answer_is_in_flight() {
        let mut answer = PermissionAnswer::new();
        let allow = option("allow", PermissionOptionKind::Allow);
        let deny = option("deny", PermissionOptionKind::Deny);
        answer.commit(allow.clone());

        assert!(!answer.commit(deny));

        assert_eq!(answer.committed(), Some(&allow));
    }

    #[test]
    fn a_failed_answer_restores_the_options() {
        let mut answer = PermissionAnswer::new();
        let allow = option("allow", PermissionOptionKind::Allow);
        let deny = option("deny", PermissionOptionKind::Deny);
        answer.commit(allow);

        answer.restore();

        assert!(answer.committed().is_none());
        assert!(answer.commit(deny.clone()));
        assert_eq!(answer.committed(), Some(&deny));
    }
}
