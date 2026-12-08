mod approvals;
mod arm;
mod changes;
mod chat;
mod draft;
mod health;
mod net;
mod roster;
mod seat;
mod setup;
mod sync_worker;
mod theme;
mod tools;
mod tuck;
mod ui;

use std::io::IsTerminal;

pub fn run() -> Result<(), String> {
    if !std::io::stdout().is_terminal() {
        return Err(
            "whelk draws a screen and stdout is not a terminal. Run it in one, or use a \
             whelk command that pipes, such as `whelk ask`."
                .to_string(),
        );
    }
    if let Some((zone, offset)) = detect_local_timezone() {
        whelk_server_client::set_local_timezone(zone, offset);
    }
    ui::run().map_err(|problem| problem.to_string())
}

fn detect_local_timezone() -> Option<(String, i64)> {
    let link = std::fs::read_link("/etc/localtime").ok();
    let zone = zone_from_sources(link.as_deref(), std::env::var("TZ").ok())?;
    let output = std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()?;
    let printed = String::from_utf8(output.stdout).ok()?;
    Some((zone, offset_minutes(printed.trim())?))
}

fn zone_from_sources(
    localtime_link: Option<&std::path::Path>,
    tz: Option<String>,
) -> Option<String> {
    localtime_link
        .and_then(std::path::Path::to_str)
        .and_then(|path| path.split("zoneinfo/").nth(1))
        .map(str::to_string)
        .or(tz)
        .filter(|zone| !zone.trim().is_empty())
}

fn offset_minutes(printed: &str) -> Option<i64> {
    let sign = if printed.starts_with('-') { -1 } else { 1 };
    let digits: String = printed.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 4 {
        return None;
    }
    let hours: i64 = digits[0..2].parse().ok()?;
    let minutes: i64 = digits[2..4].parse().ok()?;
    Some(sign * (hours * 60 + minutes))
}

#[cfg(test)]
mod tests {
    use super::{offset_minutes, zone_from_sources};
    use std::path::Path;

    #[test]
    fn the_localtime_link_names_the_zone_and_wins_over_tz() {
        let zone = zone_from_sources(
            Some(Path::new("/usr/share/zoneinfo/America/New_York")),
            Some("Europe/Paris".to_string()),
        );
        assert_eq!(zone, Some("America/New_York".to_string()));
    }

    #[test]
    fn tz_names_the_zone_when_no_link_is_present() {
        let zone = zone_from_sources(None, Some("Europe/Paris".to_string()));
        assert_eq!(zone, Some("Europe/Paris".to_string()));
    }

    #[test]
    fn no_source_yields_no_zone() {
        assert_eq!(zone_from_sources(None, None), None);
        assert_eq!(zone_from_sources(None, Some("  ".to_string())), None);
    }

    #[test]
    fn the_offset_reads_the_sign_and_the_digits() {
        assert_eq!(offset_minutes("+0530"), Some(330));
        assert_eq!(offset_minutes("-0800"), Some(-480));
        assert_eq!(offset_minutes("+00"), None);
    }
}
