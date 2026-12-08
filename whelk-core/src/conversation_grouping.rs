#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayBucket {
    Today,
    Yesterday,
    PreviousSevenDays,
    PreviousThirtyDays,
    Month { year: i32, month: u32 },
}

impl DayBucket {
    pub fn rank(self) -> i64 {
        match self {
            DayBucket::Today => 0,
            DayBucket::Yesterday => 1,
            DayBucket::PreviousSevenDays => 2,
            DayBucket::PreviousThirtyDays => 3,
            DayBucket::Month { year, month } => {
                4 + (1_000_000 - (i64::from(year) * 12 + i64::from(month)))
            }
        }
    }
}

fn local_day(millis: i64, utc_offset_seconds: i32) -> i64 {
    let local = millis + i64::from(utc_offset_seconds) * 1000;
    local.div_euclid(86_400_000)
}

fn civil_from_days(day: i64) -> (i32, u32) {
    let z = day + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32)
}

#[uniffi::export]
pub fn day_bucket(updated_at_millis: i64, now_millis: i64, utc_offset_seconds: i32) -> DayBucket {
    let days = local_day(now_millis, utc_offset_seconds)
        - local_day(updated_at_millis, utc_offset_seconds);

    if days <= 0 {
        return DayBucket::Today;
    }
    if days == 1 {
        return DayBucket::Yesterday;
    }
    if days < 7 {
        return DayBucket::PreviousSevenDays;
    }
    if days < 30 {
        return DayBucket::PreviousThirtyDays;
    }
    let (year, month) = civil_from_days(local_day(updated_at_millis, utc_offset_seconds));
    DayBucket::Month { year, month }
}

#[uniffi::export]
pub fn day_bucket_rank(bucket: DayBucket) -> i64 {
    bucket.rank()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_786_968_000_000;
    const DAY: i64 = 86_400_000;

    #[test]
    fn the_four_fixed_windows() {
        assert_eq!(day_bucket(NOW, NOW, 0), DayBucket::Today);
        assert_eq!(day_bucket(NOW - DAY, NOW, 0), DayBucket::Yesterday);
        assert_eq!(
            day_bucket(NOW - 2 * DAY, NOW, 0),
            DayBucket::PreviousSevenDays
        );
        assert_eq!(
            day_bucket(NOW - 6 * DAY, NOW, 0),
            DayBucket::PreviousSevenDays
        );
        assert_eq!(
            day_bucket(NOW - 7 * DAY, NOW, 0),
            DayBucket::PreviousThirtyDays
        );
        assert_eq!(
            day_bucket(NOW - 29 * DAY, NOW, 0),
            DayBucket::PreviousThirtyDays
        );
    }

    #[test]
    fn thirty_days_is_a_month_group_and_twenty_nine_is_not() {
        assert_eq!(
            day_bucket(NOW - 29 * DAY, NOW, 0),
            DayBucket::PreviousThirtyDays
        );
        assert!(matches!(
            day_bucket(NOW - 30 * DAY, NOW, 0),
            DayBucket::Month { .. }
        ));
    }

    #[test]
    fn a_timestamp_in_the_future_is_today() {
        assert_eq!(day_bucket(NOW + DAY, NOW, 0), DayBucket::Today);
        assert_eq!(day_bucket(NOW + 400 * DAY, NOW, 0), DayBucket::Today);
    }

    #[test]
    fn the_offset_moves_the_boundary() {
        let late = 1_787_009_400_000;
        let after = late + 3_600_000;

        assert_eq!(day_bucket(late, after, 0), DayBucket::Yesterday);
        assert_eq!(day_bucket(late, after, 10 * 3600), DayBucket::Today);
    }

    #[test]
    fn a_date_before_the_epoch_still_groups() {
        let before = -1000;
        let bucket = day_bucket(before, NOW, 0);
        assert_eq!(
            bucket,
            DayBucket::Month {
                year: 1969,
                month: 12
            }
        );
    }

    #[test]
    fn month_groups_sort_after_the_windows_and_newest_first() {
        let june = DayBucket::Month {
            year: 2026,
            month: 6,
        };
        let may = DayBucket::Month {
            year: 2026,
            month: 5,
        };
        let last_year = DayBucket::Month {
            year: 2025,
            month: 12,
        };

        assert!(DayBucket::PreviousThirtyDays.rank() < june.rank());
        assert!(june.rank() < may.rank());
        assert!(may.rank() < last_year.rank());
    }

    #[test]
    fn the_civil_date_is_exact() {
        assert_eq!(civil_from_days(local_day(1_709_208_000_000, 0)), (2024, 2));
        assert_eq!(civil_from_days(local_day(1_767_225_600_000, 0)), (2026, 1));
        assert_eq!(civil_from_days(local_day(1_767_225_599_000, 0)), (2025, 12));
    }
}
