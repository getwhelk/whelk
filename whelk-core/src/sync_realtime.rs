pub const SYNC_LONG_POLL_WAIT_MS: u64 = 25_000;

pub const SYNC_LONG_POLL_MAX_MS: u64 = 55_000;

const SYNC_BACKOFF_BASE_MS: u64 = 1_000;
const SYNC_BACKOFF_MAX_MS: u64 = 30_000;

#[uniffi::export]
pub fn sync_reconnect_backoff_ms(attempt: u32) -> u64 {
    if attempt == 0 {
        return 0;
    }
    let shift = (attempt - 1).min(31);
    SYNC_BACKOFF_BASE_MS
        .saturating_mul(1u64 << shift)
        .min(SYNC_BACKOFF_MAX_MS)
}

#[uniffi::export]
pub fn sync_long_poll_wait_ms(requested: u64) -> u64 {
    requested.min(SYNC_LONG_POLL_MAX_MS)
}

#[uniffi::export]
pub fn sync_long_poll_default_ms() -> u64 {
    SYNC_LONG_POLL_WAIT_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backoff_doubles_from_one_second_and_stops_at_thirty() {
        assert_eq!(sync_reconnect_backoff_ms(0), 0);
        assert_eq!(sync_reconnect_backoff_ms(1), 1_000);
        assert_eq!(sync_reconnect_backoff_ms(2), 2_000);
        assert_eq!(sync_reconnect_backoff_ms(3), 4_000);
        assert_eq!(sync_reconnect_backoff_ms(100), 30_000);
    }

    #[test]
    fn the_long_poll_wait_is_clamped_to_its_maximum() {
        assert_eq!(sync_long_poll_wait_ms(25_000), 25_000);
        assert_eq!(sync_long_poll_wait_ms(600_000), SYNC_LONG_POLL_MAX_MS);
        assert_eq!(sync_long_poll_default_ms(), SYNC_LONG_POLL_WAIT_MS);
    }
}
