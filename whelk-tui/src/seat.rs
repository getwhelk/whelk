use std::time::Duration;

use whelk_core::seat::{check_roster_seat, seat_high_water_after};
pub use whelk_core::seat_report::{
    parse_lease, SeatError, SeatReport, LEGACY_ORG_LICENSE_KEY, ORG_LICENSE_KEY, SEAT_CLOCK_KEY,
    SEAT_DEVICE_KEY, SEAT_HOLDER_KEY, SEAT_LEASE_KEY, SEAT_SERVER_KEY,
};

const PATIENCE: Duration = Duration::from_secs(6);
const DAY_SECONDS: i64 = 86_400;

pub fn bump(current: i64, seen: i64) -> i64 {
    seat_high_water_after(seen, current)
}

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

pub fn roster_report(
    lease: Option<&str>,
    device_key: Option<&str>,
    now: i64,
    highest_seen: i64,
) -> SeatReport {
    let (Some(lease), Some(device_key)) = (
        lease.map(str::trim).filter(|it| !it.is_empty()),
        device_key.map(str::trim).filter(|it| !it.is_empty()),
    ) else {
        return whelk_core::seat_report::absent_report();
    };
    let status = check_roster_seat(lease.to_string(), device_key.to_string(), now, highest_seen);
    whelk_core::seat_report::roster_report(&status, now, day)
}

fn day(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(DAY_SECONDS));
    format!("{year:04}-{month:02}-{day:02}")
}

fn civil_from_days(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day_of_month = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year, month as u32, day_of_month as u32)
}

pub fn accept_seat(
    base_url: &str,
    token: Option<&str>,
    code: &str,
    sub: &str,
) -> Result<String, SeatError> {
    let body = post_json(
        base_url,
        "/seat/accept",
        token,
        &serde_json::json!({ "code": code, "sub": sub }),
    )?;
    parse_lease(&body)
}

pub fn renew_seat(base_url: &str, token: Option<&str>, sub: &str) -> Result<String, SeatError> {
    let body = post_json(
        base_url,
        "/seat/renew",
        token,
        &serde_json::json!({ "sub": sub }),
    )?;
    parse_lease(&body)
}

pub fn fetch_device_key(base_url: &str, token: Option<&str>) -> Option<String> {
    let body = get(base_url, "/app", token).ok()?;
    let handshake = whelk_core::hub_wire::hub_handshake(200, body);
    handshake
        .device_public_key
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .http_status_as_error(false)
        .build()
        .into()
}

fn url(base_url: &str, path: &str) -> String {
    format!("{}{path}", base_url.trim_end_matches('/'))
}

fn read(
    answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<String, SeatError> {
    let mut response = answer.map_err(|error| SeatError::Unreachable(error.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| SeatError::Unreadable(error.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(SeatError::Refused { status, body });
    }
    Ok(body)
}

fn get(base_url: &str, path: &str, token: Option<&str>) -> Result<String, SeatError> {
    let mut request = agent().get(&url(base_url, path));
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    read(request.call())
}

fn post_json(
    base_url: &str,
    path: &str,
    token: Option<&str>,
    body: &serde_json::Value,
) -> Result<String, SeatError> {
    let mut request = agent().post(&url(base_url, path));
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    read(request.send_json(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_only_ever_moves_forward() {
        assert_eq!(bump(100, 50), 100);
        assert_eq!(bump(100, 150), 150);
    }

    #[test]
    fn a_unix_second_reads_as_a_calendar_day() {
        assert_eq!(day(1_700_000_000), "2023-11-14");
    }

    #[test]
    fn the_report_renews_line_uses_this_client_date_format() {
        assert!(day(1_700_000_000).contains('-'));
    }
}
