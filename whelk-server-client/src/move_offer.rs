const CLOUD_KIND: &str = "anthropic";

pub const SENTENCE: &str = "A cloud provider answered this turn. Move to a model you run, on this device or on your network.";

pub fn has_local_server<'a>(kinds: impl IntoIterator<Item = &'a str>) -> bool {
    kinds.into_iter().any(|kind| kind != CLOUD_KIND)
}

#[derive(Debug, Default)]
pub struct MoveOffer {
    dismissed: bool,
}

impl MoveOffer {
    pub fn shows(&self, answered_by_cloud: bool, has_local_server: bool) -> bool {
        answered_by_cloud && !has_local_server && !self.dismissed
    }

    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_answer_with_no_server_shows_the_offer() {
        assert!(MoveOffer::default().shows(true, false));
    }

    #[test]
    fn a_dismissed_offer_stays_hidden_for_the_session() {
        let mut offer = MoveOffer::default();
        offer.dismiss();
        assert!(!offer.shows(true, false));
    }

    #[test]
    fn a_configured_server_or_a_local_answer_hides_the_offer() {
        let offer = MoveOffer::default();
        assert!(!offer.shows(true, true));
        assert!(!offer.shows(false, false));
    }

    #[test]
    fn only_a_row_that_is_not_a_cloud_key_counts_as_a_server() {
        assert!(!has_local_server(["anthropic"]));
        assert!(!has_local_server([]));
        assert!(has_local_server(["anthropic", "openai_compat"]));
        assert!(has_local_server(["whelk_daemon"]));
    }

    #[test]
    fn the_sentence_never_calls_the_cloud_route_private() {
        let lowered = SENTENCE.to_lowercase();
        assert!(!lowered.contains("private") && !lowered.contains("anonymous"));
    }
}
