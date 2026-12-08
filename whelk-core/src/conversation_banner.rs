#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConversationBanner {
    None,
    BrokenSeal,
    TurnError,
}

#[uniffi::export]
pub fn conversation_banner(seal_broken: bool, turn_failed: bool) -> ConversationBanner {
    if turn_failed {
        ConversationBanner::TurnError
    } else if seal_broken {
        ConversationBanner::BrokenSeal
    } else {
        ConversationBanner::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_turn_wins_over_a_broken_seal() {
        assert_eq!(
            conversation_banner(true, true),
            ConversationBanner::TurnError
        );
        assert_eq!(
            conversation_banner(false, true),
            ConversationBanner::TurnError
        );
    }

    #[test]
    fn a_broken_seal_shows_when_no_turn_failed() {
        assert_eq!(
            conversation_banner(true, false),
            ConversationBanner::BrokenSeal
        );
    }

    #[test]
    fn no_banner_shows_when_nothing_is_wrong() {
        assert_eq!(conversation_banner(false, false), ConversationBanner::None);
    }
}
