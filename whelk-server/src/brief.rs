//! The scheduled brief (WHK-1166, ADR-0079/ADR-0068). On a cadence the person
//! sets, the server folds its sessions into a digest and, when one waits on the
//! person, sends a content-free wake. The client wakes, reads the digest and
//! the pending actions from the surfaces it already has (GET /sessions, the
//! permission card), so the wake carries no words and no service sees the
//! brief. The brief composes nothing new to send: it points the person at what
//! already waits.

use std::sync::Arc;
use std::time::Duration;

use crate::http::AppState;
use crate::session::Waker;

/// The wake asks the client to catch up within the hour. It carries no content.
const BRIEF_WAKE_EXPIRES_SECS: u64 = 3600;

/// The person's cadence, in seconds, or none when the brief is off. Zero and a
/// value the server cannot read both read as off.
pub fn interval_from_env() -> Option<Duration> {
    let secs: u64 = std::env::var("WHELK_SERVER_BRIEF_INTERVAL_SECS")
        .ok()?
        .trim()
        .parse()
        .ok()?;
    (secs > 0).then(|| Duration::from_secs(secs))
}

/// A brief is due when any session is waiting on the person. A quiet server
/// wakes nobody.
pub fn brief_is_due(digest: &crate::digest::Digest) -> bool {
    digest.awaiting_you > 0
}

/// Run the brief on its cadence until the server stops. The first full interval
/// passes before the first brief, so a restart does not wake the person at once.
pub async fn run(state: Arc<AppState>, interval: Duration, wake: Waker) {
    let mut tick = tokio::time::interval(interval);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    loop {
        tick.tick().await;
        let digest = crate::digest::digest(state.sessions.digests());
        if brief_is_due(&digest) {
            wake(BRIEF_WAKE_EXPIRES_SECS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::{Digest, SessionDigest};

    fn digest(awaiting: usize) -> Digest {
        Digest {
            sessions: vec![SessionDigest::default()],
            quiet: 0,
            awaiting_you: awaiting,
        }
    }

    #[test]
    fn a_brief_fires_only_when_a_session_waits_on_the_person() {
        assert!(brief_is_due(&digest(1)));
        assert!(brief_is_due(&digest(3)));
        assert!(!brief_is_due(&digest(0)));
    }

    #[test]
    fn the_cadence_is_off_unless_the_operator_sets_a_positive_interval() {
        std::env::remove_var("WHELK_SERVER_BRIEF_INTERVAL_SECS");
        assert_eq!(interval_from_env(), None);
        std::env::set_var("WHELK_SERVER_BRIEF_INTERVAL_SECS", "0");
        assert_eq!(interval_from_env(), None);
        std::env::set_var("WHELK_SERVER_BRIEF_INTERVAL_SECS", "not a number");
        assert_eq!(interval_from_env(), None);
        std::env::set_var("WHELK_SERVER_BRIEF_INTERVAL_SECS", "900");
        assert_eq!(interval_from_env(), Some(Duration::from_secs(900)));
        std::env::remove_var("WHELK_SERVER_BRIEF_INTERVAL_SECS");
    }
}
