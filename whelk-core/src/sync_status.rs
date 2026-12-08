#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncPhase {
    Stopped,
    Idle,
    Syncing,
    Offline,
    Error,
}

#[derive(uniffi::Record, Clone, PartialEq, Eq, Debug)]
pub struct SyncStatus {
    pub phase: SyncPhase,
    pub pending_to_send: u32,
    pub pending_to_apply: u32,
    pub last_synced_at_secs: Option<i64>,
    pub error: Option<String>,
}

#[derive(uniffi::Record, Clone, PartialEq, Eq, Debug)]
pub struct SyncFacts {
    pub started: bool,
    pub in_flight: u32,
    pub online: bool,
    pub pending_to_send: u32,
    pub pending_to_apply: u32,
    pub last_synced_at_secs: Option<i64>,
    pub error: Option<String>,
    pub attempt: u32,
}

#[derive(uniffi::Enum, Clone, PartialEq, Eq, Debug)]
pub enum SyncEvent {
    Started,
    Stopped,
    FlightBegan,
    CaughtUp { at_secs: i64, pending_to_send: u32 },
    Unreachable,
    Failed { sentence: String },
}

#[uniffi::export]
pub fn sync_begin() -> SyncFacts {
    SyncFacts {
        started: false,
        in_flight: 0,
        online: true,
        pending_to_send: 0,
        pending_to_apply: 0,
        last_synced_at_secs: None,
        error: None,
        attempt: 0,
    }
}

#[uniffi::export]
pub fn sync_advance(facts: SyncFacts, event: SyncEvent) -> SyncFacts {
    let mut next = facts;
    match event {
        SyncEvent::Started => {
            next.started = true;
            next.online = true;
            next.error = None;
            next.attempt = 0;
        }
        SyncEvent::Stopped => {
            next.started = false;
            next.in_flight = 0;
            next.online = true;
            next.error = None;
            next.attempt = 0;
        }
        SyncEvent::FlightBegan => {
            next.in_flight = next.in_flight.saturating_add(1);
        }
        SyncEvent::CaughtUp {
            at_secs,
            pending_to_send,
        } => {
            next.in_flight = next.in_flight.saturating_sub(1);
            next.online = true;
            next.error = None;
            next.attempt = 0;
            next.last_synced_at_secs = Some(at_secs);
            next.pending_to_send = pending_to_send;
        }
        SyncEvent::Unreachable => {
            next.in_flight = next.in_flight.saturating_sub(1);
            next.online = false;
            next.error = None;
            next.attempt = next.attempt.saturating_add(1);
        }
        SyncEvent::Failed { sentence } => {
            next.in_flight = next.in_flight.saturating_sub(1);
            next.online = true;
            next.error = Some(sentence);
            next.attempt = next.attempt.saturating_add(1);
        }
    }
    next
}

#[uniffi::export]
pub fn sync_status(facts: SyncFacts) -> SyncStatus {
    let phase = if !facts.started {
        SyncPhase::Stopped
    } else if facts.in_flight > 0 {
        SyncPhase::Syncing
    } else if facts.error.is_some() {
        SyncPhase::Error
    } else if !facts.online {
        SyncPhase::Offline
    } else {
        SyncPhase::Idle
    };
    SyncStatus {
        phase,
        pending_to_send: facts.pending_to_send,
        pending_to_apply: facts.pending_to_apply,
        last_synced_at_secs: facts.last_synced_at_secs,
        error: if phase == SyncPhase::Error {
            facts.error
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> SyncFacts {
        sync_advance(sync_begin(), SyncEvent::Started)
    }

    #[test]
    fn a_fresh_scheduler_is_stopped() {
        assert_eq!(sync_status(sync_begin()).phase, SyncPhase::Stopped);
    }

    #[test]
    fn a_started_and_caught_up_device_is_idle() {
        let facts = sync_advance(
            running(),
            SyncEvent::CaughtUp {
                at_secs: 1_700,
                pending_to_send: 0,
            },
        );
        assert_eq!(sync_status(facts).phase, SyncPhase::Idle);
    }

    #[test]
    fn a_stop_returns_the_scheduler_to_stopped() {
        let facts = sync_advance(running(), SyncEvent::Stopped);
        assert_eq!(sync_status(facts).phase, SyncPhase::Stopped);
    }

    #[test]
    fn a_flight_in_progress_shows_syncing() {
        let facts = sync_advance(running(), SyncEvent::FlightBegan);
        assert_eq!(sync_status(facts).phase, SyncPhase::Syncing);
    }

    #[test]
    fn a_run_in_flight_shows_syncing_even_with_a_past_error() {
        let mut facts = sync_advance(running(), SyncEvent::FlightBegan);
        facts = sync_advance(facts, SyncEvent::FlightBegan);
        facts = sync_advance(
            facts,
            SyncEvent::Failed {
                sentence: "x".into(),
            },
        );
        let status = sync_status(facts);
        assert_eq!(status.phase, SyncPhase::Syncing);
        assert_eq!(status.error, None);
    }

    #[test]
    fn a_reach_failure_is_offline_not_error() {
        let facts = sync_advance(
            sync_advance(running(), SyncEvent::FlightBegan),
            SyncEvent::Unreachable,
        );
        assert_eq!(sync_status(facts).phase, SyncPhase::Offline);
    }

    #[test]
    fn a_non_reach_error_shows_the_reason() {
        let facts = sync_advance(
            sync_advance(running(), SyncEvent::FlightBegan),
            SyncEvent::Failed {
                sentence: "the server refused and answered 401".into(),
            },
        );
        let status = sync_status(facts);
        assert_eq!(status.phase, SyncPhase::Error);
        assert_eq!(
            status.error.as_deref(),
            Some("the server refused and answered 401")
        );
    }

    #[test]
    fn a_failure_raises_the_backoff_attempt_and_a_catch_up_clears_it() {
        let mut facts = sync_advance(running(), SyncEvent::FlightBegan);
        facts = sync_advance(
            facts,
            SyncEvent::Failed {
                sentence: "x".into(),
            },
        );
        assert_eq!(facts.attempt, 1);
        facts = sync_advance(facts, SyncEvent::FlightBegan);
        facts = sync_advance(facts, SyncEvent::Unreachable);
        assert_eq!(facts.attempt, 2);
        facts = sync_advance(facts, SyncEvent::FlightBegan);
        facts = sync_advance(
            facts,
            SyncEvent::CaughtUp {
                at_secs: 1,
                pending_to_send: 0,
            },
        );
        assert_eq!(facts.attempt, 0);
    }

    #[test]
    fn the_counts_and_time_travel_through() {
        let facts = sync_advance(
            sync_advance(running(), SyncEvent::FlightBegan),
            SyncEvent::CaughtUp {
                at_secs: 42,
                pending_to_send: 4,
            },
        );
        let status = sync_status(SyncFacts {
            pending_to_apply: 7,
            ..facts
        });
        assert_eq!(status.pending_to_send, 4);
        assert_eq!(status.pending_to_apply, 7);
        assert_eq!(status.last_synced_at_secs, Some(42));
    }
}
