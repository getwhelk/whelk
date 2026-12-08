use crate::seat::{
    check_seat, seat_lease_grace_seconds, HeldSeat, RosterSeat, RosterStatus, SeatProblem,
    SeatStage, SeatStatus,
};

pub const SEAT_LEASE_KEY: &str = "app.whelk.seat-lease";
pub const ORG_LICENSE_KEY: &str = "app.whelk.seat-license";
pub const LEGACY_ORG_LICENSE_KEY: &str = "app.whelk.org-license";
pub const SEAT_CLOCK_KEY: &str = "app.whelk.seat-clock";
pub const SEAT_SERVER_KEY: &str = "app.whelk.seat-server";
pub const SEAT_HOLDER_KEY: &str = "app.whelk.seat-holder";
pub const SEAT_DEVICE_KEY: &str = "app.whelk.seat-device-key";

const DAY_SECONDS: i64 = 86_400;
const FINAL_WEEK_SECONDS: i64 = 7 * DAY_SECONDS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeatCredential {
    Lease,
    ServerToken,
}

#[uniffi::export]
pub fn credential_in_effect(
    server_id: String,
    seat_server: Option<String>,
    seat_lease: Option<String>,
) -> SeatCredential {
    match (seat_server, seat_lease) {
        (Some(seat_server), Some(lease))
            if seat_server == server_id && !lease.trim().is_empty() =>
        {
            SeatCredential::Lease
        }
        _ => SeatCredential::ServerToken,
    }
}

#[uniffi::export]
pub fn bearer_for_server(
    server_id: String,
    server_token: Option<String>,
    seat_server: Option<String>,
    seat_lease: Option<String>,
) -> Option<String> {
    match credential_in_effect(server_id, seat_server, seat_lease.clone()) {
        SeatCredential::Lease => seat_lease,
        SeatCredential::ServerToken => server_token,
    }
}

#[uniffi::export]
pub fn seat_stage(within_grace: bool, exp: i64, now: i64) -> SeatStage {
    if within_grace {
        SeatStage::Grace
    } else if let Some(days) = final_week_days(exp, now) {
        SeatStage::PreLapse { days }
    } else {
        SeatStage::Valid
    }
}

pub fn seat_is_refusal(status: u16) -> bool {
    status == 401 || status == 403
}

pub fn seat_has_other_credential(lease: Option<&str>, member: Option<&str>) -> bool {
    let member = member.map(str::trim).filter(|it| !it.is_empty());
    let lease = lease.map(str::trim);
    member.is_some() && member != lease
}

pub type DayFormatter = fn(i64) -> String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatReport {
    pub lines: Vec<String>,
    pub warning: Option<String>,
    pub caution: Option<String>,
    pub stage: SeatStage,
}

impl SeatReport {
    pub fn has_seat(&self) -> bool {
        self.stage != SeatStage::Absent
    }

    pub fn is_failure(&self) -> bool {
        self.stage == SeatStage::Lapsed
    }
}

pub fn absent_report() -> SeatReport {
    SeatReport {
        lines: vec![
            "You have no seat on a server. Whelk works fully without one. If someone sent you an invite, pair with their Whelk Server first, then join."
                .to_string(),
        ],
        warning: None,
        caution: None,
        stage: SeatStage::Absent,
    }
}

pub fn report(
    license: Option<&str>,
    lease: Option<&str>,
    now: i64,
    highest_seen: i64,
    day: DayFormatter,
) -> SeatReport {
    let (Some(license), Some(lease)) = (
        license.map(str::trim).filter(|token| !token.is_empty()),
        lease.map(str::trim).filter(|token| !token.is_empty()),
    ) else {
        return absent_report();
    };
    report_from_status(
        &check_seat(license.to_string(), lease.to_string(), now, highest_seen),
        now,
        day,
    )
}

pub fn report_from_status(status: &SeatStatus, now: i64, day: DayFormatter) -> SeatReport {
    match status {
        SeatStatus::Valid { seat } => valid_report(seat, now, day),
        SeatStatus::Invalid { problem } => SeatReport {
            lines: vec![problem_sentence(problem, day)],
            warning: None,
            caution: None,
            stage: SeatStage::Lapsed,
        },
    }
}

fn valid_report(seat: &HeldSeat, now: i64, day: DayFormatter) -> SeatReport {
    SeatReport {
        lines: vec![
            format!("Organization: {}", seat.license.org),
            format!("Plan: {}", plan(&seat.license.tier)),
            format!("One of {} seats", seat.license.seats),
            format!("Held by {}", holder_of(seat)),
            format!("Renews {}", day(seat.lease.exp)),
        ],
        warning: seat.within_grace.then(|| {
            format!(
                "This seat expired. It keeps working until {}. Ask your operator for a new invite before then.",
                day(seat.lease.exp + seat_lease_grace_seconds())
            )
        }),
        caution: pre_lapse_caution(seat, now),
        stage: seat_stage(seat.within_grace, seat.lease.exp, now),
    }
}

pub fn roster_report(status: &RosterStatus, now: i64, day: DayFormatter) -> SeatReport {
    match status {
        RosterStatus::Valid { seat } => roster_valid_report(seat, now, day),
        RosterStatus::Invalid { problem } => SeatReport {
            lines: vec![problem_sentence(problem, day)],
            warning: None,
            caution: None,
            stage: SeatStage::Lapsed,
        },
    }
}

fn roster_valid_report(seat: &RosterSeat, now: i64, day: DayFormatter) -> SeatReport {
    let holder = roster_holder(seat);
    SeatReport {
        lines: vec![
            format!("Held by {holder}"),
            format!("Renews {}", day(seat.lease.exp)),
        ],
        warning: seat.within_grace.then(|| {
            format!(
                "This seat expired. It keeps working until {}. Ask your operator for a new invite before then.",
                day(seat.lease.exp + seat_lease_grace_seconds())
            )
        }),
        caution: pre_lapse_caution_for(seat.within_grace, seat.lease.exp, now),
        stage: seat_stage(seat.within_grace, seat.lease.exp, now),
    }
}

fn roster_holder(seat: &RosterSeat) -> String {
    let holder = seat.lease.sub.trim();
    if holder.is_empty() {
        seat.lease.seat_id.clone()
    } else {
        holder.to_string()
    }
}

fn pre_lapse_caution(seat: &HeldSeat, now: i64) -> Option<String> {
    pre_lapse_caution_for(seat.within_grace, seat.lease.exp, now)
}

fn pre_lapse_caution_for(within_grace: bool, exp: i64, now: i64) -> Option<String> {
    if within_grace {
        return None;
    }
    final_week_days(exp, now).map(|days| {
        format!(
            "This seat renews in {days} {}. If it does not, this device gives up the seat, and Whelk \
             keeps working.",
            if days == 1 { "day" } else { "days" }
        )
    })
}

pub fn final_week_days(exp: i64, now: i64) -> Option<i64> {
    let remaining = exp - now;
    if (1..=FINAL_WEEK_SECONDS).contains(&remaining) {
        Some(((remaining + DAY_SECONDS - 1) / DAY_SECONDS).max(1))
    } else {
        None
    }
}

fn holder_of(seat: &HeldSeat) -> String {
    let holder = seat.lease.sub.trim();
    if holder.is_empty() {
        seat.lease.seat_id.clone()
    } else {
        holder.to_string()
    }
}

pub fn plan(tier: &str) -> String {
    match tier.trim().to_ascii_lowercase().as_str() {
        "teams" | "" | "enterprise" => "Whelk Enterprise".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("Whelk {}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => "Whelk Enterprise".to_string(),
            }
        }
    }
}

pub fn problem_sentence(problem: &SeatProblem, day: DayFormatter) -> String {
    match problem {
        SeatProblem::Malformed => {
            "That seat could not be read. Ask your operator for a new invite.".to_string()
        }
        SeatProblem::NoRootKeyInBuild => "This build of Whelk cannot check a seat. That is a \
                                          problem with the app rather than with your seat."
            .to_string(),
        SeatProblem::UnknownRootKey { kid } => format!(
            "This seat was issued for a key this build of Whelk does not carry ({kid}). Update the \
             app, then redeem a new invite."
        ),
        SeatProblem::LicenseSignatureRejected => "Your server's license was not issued by Whelk, \
                                                  or it was changed after it was issued. Ask your \
                                                  operator for a new invite."
            .to_string(),
        SeatProblem::LeaseSignatureRejected => "This seat was not issued for your server's \
                                                license. Ask your operator for a new invite."
            .to_string(),
        SeatProblem::LicenseExpired { at } => format!(
            "The Enterprise license on your server ran out on {}. Your seat is paused until it is renewed.",
            day(*at)
        ),
        SeatProblem::LicenseNotYetValid { at } => format!(
            "The Enterprise license on your server starts on {}. If that date has passed, check this device's clock.",
            day(*at)
        ),
        SeatProblem::LeaseExpired { at } => format!(
            "This seat ran out on {} and its grace period is over, so it can no longer be \
             renewed. Ask whoever runs the server to remove the seat and send a fresh invite, \
             then join again.",
            day(*at)
        ),
        SeatProblem::LeaseNotYetValid { at } => format!(
            "This seat starts on {}. If that date has passed, check this device's clock.",
            day(*at)
        ),
        SeatProblem::LeaseFromAnotherOrg {
            license_org,
            lease_org,
        } => format!(
            "This seat is for {lease_org} but this device holds a license for {license_org}. Redeem \
             an invite for the right organization."
        ),
        SeatProblem::ClockWentBackwards { highest_seen } => format!(
            "This device's clock is behind a time Whelk has already seen ({}). Set the clock, then \
             open Whelk again.",
            day(*highest_seen)
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeatError {
    Unreachable(String),
    Refused { status: u16, body: String },
    Unreadable(String),
}

impl SeatError {
    pub fn sentence(&self) -> String {
        match self {
            SeatError::Unreachable(_) => {
                "Whelk could not reach the server that holds your seat. Check that it \
                                          is running and that you can reach it, then try again."
                    .to_string()
            }
            SeatError::Refused { status, body } => {
                let detail = read_error(body);
                if seat_is_refusal(*status) {
                    "The server that holds your seat refused this device. Check that this server is paired and \
                     that its key is current."
                        .to_string()
                } else if let Some(detail) = detail {
                    format!(
                        "The server that holds your seat refused the request ({status}): {detail}"
                    )
                } else {
                    format!("The server that holds your seat refused the request ({status}).")
                }
            }
            SeatError::Unreadable(_) => {
                "The server that holds your seat answered in a way Whelk could not \
                                         read. Update the app, then try again."
                    .to_string()
            }
        }
    }
}

fn read_error(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_string)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseSummary {
    pub org: String,
    pub seats: u32,
    pub assigned: u32,
    pub exp: i64,
    pub license: String,
}

pub fn parse_lease(body: &str) -> Result<String, SeatError> {
    let value = serde_json::from_str::<serde_json::Value>(body)
        .map_err(|error| SeatError::Unreadable(error.to_string()))?;
    value
        .get("lease")
        .and_then(|lease| lease.as_str())
        .filter(|lease| !lease.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| SeatError::Unreadable("no lease in the answer".to_string()))
}

pub fn parse_license(body: &str) -> Result<Option<LicenseSummary>, SeatError> {
    let value = serde_json::from_str::<serde_json::Value>(body)
        .map_err(|error| SeatError::Unreadable(error.to_string()))?;
    if value.get("active").and_then(|active| active.as_bool()) == Some(false) {
        return Ok(None);
    }
    let Some(license) = value
        .get("license")
        .and_then(|value| value.as_str())
        .filter(|license| !license.trim().is_empty())
    else {
        return Ok(None);
    };
    Ok(Some(LicenseSummary {
        org: value
            .get("org")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        seats: value
            .get("seats")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as u32,
        assigned: value
            .get("assigned")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as u32,
        exp: value
            .get("exp")
            .and_then(|value| value.as_i64())
            .unwrap_or(0),
        license: license.to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seat_holder_presents_its_lease_to_the_server_the_seat_is_on() {
        assert_eq!(
            bearer_for_server(
                "srv-1".into(),
                Some("member-token".into()),
                Some("srv-1".into()),
                Some("the-lease".into()),
            ),
            Some("the-lease".to_string()),
            "the lease is the credential for the server the seat is on"
        );
    }

    #[test]
    fn a_lease_is_never_sent_to_a_server_it_is_not_for() {
        assert_eq!(
            bearer_for_server(
                "srv-2".into(),
                Some("member-token".into()),
                Some("srv-1".into()),
                Some("the-lease".into()),
            ),
            Some("member-token".to_string()),
            "a lease for another server would only be refused there, so the server's own token stays"
        );
    }

    #[test]
    fn with_no_seat_the_servers_own_token_is_the_credential() {
        assert_eq!(
            bearer_for_server("srv-1".into(), Some("member-token".into()), None, None),
            Some("member-token".to_string())
        );
        assert_eq!(
            bearer_for_server(
                "srv-1".into(),
                Some("member-token".into()),
                Some("srv-1".into()),
                Some("   ".into()),
            ),
            Some("member-token".to_string()),
            "a blank lease is no lease"
        );
    }

    #[test]
    fn the_stage_names_the_held_lifecycle() {
        let exp = 1_000_000;
        assert_eq!(
            seat_stage(false, exp, exp - 30 * DAY_SECONDS),
            SeatStage::Valid
        );
        assert_eq!(
            seat_stage(false, exp, exp - 3 * DAY_SECONDS),
            SeatStage::PreLapse { days: 3 }
        );
        assert_eq!(seat_stage(true, exp, exp + 50), SeatStage::Grace);
    }

    #[test]
    fn the_report_reads_its_flags_from_one_stage() {
        assert_eq!(absent_report().stage, SeatStage::Absent);
        assert!(!absent_report().has_seat());
        let valid = report_from_status(&held(2_000_000_000, false), 1_000_000, iso);
        assert_eq!(valid.stage, SeatStage::Valid);
        assert!(valid.has_seat() && !valid.is_failure());
        let lapsed = report_from_status(
            &SeatStatus::Invalid {
                problem: SeatProblem::LeaseExpired { at: 1_000_000 },
            },
            2_000_000,
            iso,
        );
        assert_eq!(lapsed.stage, SeatStage::Lapsed);
        assert!(lapsed.is_failure() && lapsed.has_seat());
    }

    #[test]
    fn the_credential_in_effect_is_the_lease_only_for_its_own_server() {
        assert_eq!(
            credential_in_effect("srv-1".into(), Some("srv-1".into()), Some("lease".into())),
            SeatCredential::Lease
        );
        assert_eq!(
            credential_in_effect("srv-1".into(), Some("srv-2".into()), Some("lease".into())),
            SeatCredential::ServerToken
        );
        assert_eq!(
            credential_in_effect("srv-1".into(), None, None),
            SeatCredential::ServerToken
        );
    }

    fn iso(seconds: i64) -> String {
        let days = seconds.div_euclid(DAY_SECONDS);
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        format!("{year:04}-{m:02}-{d:02}")
    }

    #[test]
    fn no_seat_reads_as_absence() {
        let report = report(None, None, 0, 0, iso);
        assert!(!report.has_seat());
        assert!(!report.is_failure());
        assert!(report.lines[0].starts_with("You have no seat on a server."));
    }

    fn held(lease_exp: i64, within_grace: bool) -> SeatStatus {
        SeatStatus::Valid {
            seat: Box::new(HeldSeat {
                license: crate::seat::OrgLicense {
                    org: "Acme".into(),
                    tier: "teams".into(),
                    seats: 5,
                    features: vec![],
                    sub_key: "sk".into(),
                    iat: 0,
                    nbf: 0,
                    exp: 2_000_000_000,
                    kid: "k1".into(),
                },
                lease: crate::seat::SeatLease {
                    org: "Acme".into(),
                    seat_id: "s1".into(),
                    sub: "Ada".into(),
                    features: vec![],
                    iat: 0,
                    nbf: 0,
                    exp: lease_exp,
                },
                features: vec![],
                within_grace,
            }),
        }
    }

    fn apple_catalog_has(key: &str) -> bool {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../Whelk/Resources/Localizable.xcstrings");
        let text = std::fs::read_to_string(path).expect("the Apple string catalog is readable");
        let catalog: serde_json::Value =
            serde_json::from_str(&text).expect("the Apple catalog is valid JSON");
        catalog
            .get("strings")
            .and_then(|strings| strings.get(key))
            .is_some()
    }

    #[test]
    fn the_absent_line_is_the_apple_copy_verbatim() {
        assert!(
            apple_catalog_has(&absent_report().lines[0]),
            "the Rust absent line must be a key the Apple client ships: {}",
            absent_report().lines[0]
        );
    }

    #[test]
    fn the_grace_warning_is_the_apple_copy_with_its_placeholder() {
        let report = report_from_status(&held(1_000_000, true), 1_000_050, iso);
        let warning = report.warning.expect("a grace warning");
        let date = iso(1_000_000 + seat_lease_grace_seconds());
        let templated = warning.replace(&date, "%@");
        assert!(
            apple_catalog_has(&templated),
            "the Rust grace warning, with its date placeholder, must be a key the Apple client \
             ships: {templated}"
        );
    }

    #[test]
    fn the_pre_lapse_caution_names_the_days_left() {
        let report = report_from_status(&held(1_000_000 + 3 * DAY_SECONDS, false), 1_000_000, iso);
        let caution = report.caution.expect("a pre-lapse caution");
        assert!(caution.starts_with("This seat renews in 3 days."));
        assert!(caution.contains("this device gives up the seat"));
    }

    #[test]
    fn a_valid_seat_shows_the_org_seat_and_holder() {
        let report = report_from_status(&held(2_000_000_000, false), 1_000_000, iso);
        assert!(report.has_seat() && !report.is_failure());
        assert_eq!(report.lines[0], "Organization: Acme");
        assert_eq!(report.lines[2], "One of 5 seats");
        assert_eq!(report.lines[3], "Held by Ada");
    }

    #[test]
    fn a_lease_past_grace_is_a_failure() {
        let report = report_from_status(
            &SeatStatus::Invalid {
                problem: SeatProblem::LeaseExpired { at: 1_000_000 },
            },
            2_000_000,
            iso,
        );
        assert!(report.is_failure());
        assert!(report.lines[0].contains(
            "can no longer be \
             renewed"
        ));
        assert!(report.lines[0].contains("fresh invite"));
    }

    #[test]
    fn the_final_week_count_rounds_up_and_bounds_the_window() {
        assert_eq!(
            final_week_days(1_000_000 + 3 * DAY_SECONDS, 1_000_000),
            Some(3)
        );
        assert_eq!(final_week_days(1_000_000 + 1, 1_000_000), Some(1));
        assert_eq!(
            final_week_days(1_000_000 + 30 * DAY_SECONDS, 1_000_000),
            None
        );
        assert_eq!(final_week_days(999_000, 1_000_000), None);
        assert_eq!(final_week_days(1_000_000, 1_000_000), None);
    }

    #[test]
    fn a_build_with_no_root_key_says_the_app_is_the_problem() {
        let sentence = problem_sentence(&SeatProblem::NoRootKeyInBuild, iso);
        assert!(sentence.contains("problem with the app"));
    }

    #[test]
    fn a_lease_answer_gives_up_its_token_or_says_it_is_missing() {
        assert_eq!(
            parse_lease(r#"{"lease":"v4.public.l"}"#).expect("lease"),
            "v4.public.l"
        );
        assert!(parse_lease(r#"{"active":true}"#).is_err());
    }

    #[test]
    fn an_inactive_license_reads_as_none() {
        assert_eq!(
            parse_license(r#"{"active":false,"license":"v4.public.l"}"#).expect("parse"),
            None
        );
    }

    #[test]
    fn plan_names_no_teams_tier_and_titlecases_an_unknown_one() {
        assert_eq!(plan("teams"), "Whelk Enterprise");
        assert_eq!(plan(""), "Whelk Enterprise");
        assert_eq!(plan("enterprise"), "Whelk Enterprise");
        assert_eq!(plan("startup"), "Whelk Startup");
    }

    #[test]
    fn parse_license_reads_the_summary_and_none_for_empty() {
        let body =
            r#"{"org":"Acme","seats":5,"assigned":2,"exp":1800000000,"license":"v4.public.lic"}"#;
        let summary = parse_license(body).expect("parse").expect("some");
        assert_eq!(summary.org, "Acme");
        assert_eq!(summary.seats, 5);
        assert_eq!(parse_license(r#"{"license":""}"#).expect("parse"), None);
    }

    fn roster_held(lease_exp: i64, within_grace: bool) -> RosterStatus {
        RosterStatus::Valid {
            seat: RosterSeat {
                lease: crate::seat::SeatLease {
                    org: "self".into(),
                    seat_id: "s1".into(),
                    sub: "Ada".into(),
                    features: vec![],
                    iat: 0,
                    nbf: 0,
                    exp: lease_exp,
                },
                within_grace,
            },
        }
    }

    #[test]
    fn a_free_roster_seat_shows_the_holder_and_renewal_but_no_org_or_seats() {
        let report = roster_report(&roster_held(2_000_000_000, false), 1_000_000, iso);
        assert!(report.has_seat() && !report.is_failure());
        assert_eq!(
            report.lines,
            vec![
                "Held by Ada".to_string(),
                format!("Renews {}", iso(2_000_000_000))
            ]
        );
        assert!(
            report
                .lines
                .iter()
                .all(|line| !line.contains("Organization")
                    && !line.contains("seats")
                    && !line.contains("Plan")),
            "the free roster names no org, no seat count and no plan: {:?}",
            report.lines
        );
    }

    #[test]
    fn a_free_roster_seat_in_grace_warns_and_a_lapsed_one_fails() {
        let grace = roster_report(&roster_held(1_000_000, true), 1_000_050, iso);
        assert!(grace.warning.is_some());
        assert!(!grace.is_failure());
        let lapsed = roster_report(
            &RosterStatus::Invalid {
                problem: SeatProblem::LeaseExpired { at: 1_000_000 },
            },
            2_000_000,
            iso,
        );
        assert!(lapsed.is_failure());
    }

    const SEAT_RETRY_CASE_COUNT: usize = 11;

    #[test]
    fn the_seat_retry_decision_matches_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/seat-retry.json");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!("shared seat-retry fixture unreadable at {}", path.display())
        });
        let value: serde_json::Value = serde_json::from_str(&text).expect("the fixture is JSON");
        let cases = value["cases"].as_array().expect("the fixture pins cases");
        assert_eq!(
            cases.len(),
            SEAT_RETRY_CASE_COUNT,
            "seat-retry fixture case count drifted"
        );
        for case in cases {
            let name = case["name"].as_str().unwrap_or("?");
            let status = case["status"].as_u64().expect("a status") as u16;
            let lease = case["lease"].as_str();
            let member = case["member"].as_str();
            assert_eq!(
                super::seat_is_refusal(status),
                case["is_refusal"].as_bool().expect("is_refusal"),
                "seat_is_refusal disagrees with the fixture case {name:?}"
            );
            assert_eq!(
                super::seat_has_other_credential(lease, member),
                case["has_other"].as_bool().expect("has_other"),
                "seat_has_other_credential disagrees with the fixture case {name:?}"
            );
        }
    }
}
