pub const TRANSCRIPT_END_SLACK: f64 = 32.0;

#[uniffi::export]
pub fn transcript_rests_at_end(distance_from_end: f64) -> bool {
    distance_from_end <= TRANSCRIPT_END_SLACK
}

#[uniffi::export]
pub fn transcript_scrolls_to_end(conversation_changed: bool, rested_at_end: bool) -> bool {
    conversation_changed || rested_at_end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_conversation_always_lands_on_the_last_message() {
        assert!(
            transcript_scrolls_to_end(true, false),
            "a conversation opens at its end whatever the last one was showing"
        );
        assert!(transcript_scrolls_to_end(true, true));
    }

    #[test]
    fn an_update_follows_only_a_transcript_already_at_its_end() {
        assert!(transcript_scrolls_to_end(false, true));
        assert!(
            !transcript_scrolls_to_end(false, false),
            "somebody reading further up is not dragged back by a turn arriving"
        );
    }

    #[test]
    fn resting_within_the_slack_counts_as_the_end() {
        assert!(transcript_rests_at_end(0.0));
        assert!(transcript_rests_at_end(TRANSCRIPT_END_SLACK));
        assert!(!transcript_rests_at_end(TRANSCRIPT_END_SLACK + 0.5));
    }
}
