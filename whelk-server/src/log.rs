use std::sync::{Mutex, OnceLock};

pub use whelk_core::server_log::{Level, Request};
use whelk_core::server_log::{Line, Repeats};

use crate::lock::LockRecover;
use crate::product_secrets::Redactor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

pub fn resolve_format(env: Option<&str>) -> Format {
    match env.map(|raw| raw.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("text") => Format::Text,
        Some("json") => Format::Json,
        Some(other) => {
            eprintln!(
                "{}",
                line(&whelk_core::server_log::plain(
                    now_ms(),
                    Level::Warn,
                    &format!("WHELK_SERVER_LOG_FORMAT=\"{other}\" is not a format. Use text or json. Writing text.")
                ), Format::Text)
            );
            Format::Text
        }
    }
}

static FORMAT: OnceLock<Format> = OnceLock::new();
static WITHHELD: Mutex<(Vec<String>, Option<Redactor>)> = Mutex::new((Vec::new(), None));
static REPEATS: Mutex<Option<Repeats>> = Mutex::new(None);

pub fn withhold(values: impl IntoIterator<Item = String>) {
    let mut withheld = WITHHELD.lock_recover();
    let (known, redactor) = &mut *withheld;
    let before = known.len();
    for value in values {
        let value = value.trim().to_string();
        if value.len() >= 4 && !known.contains(&value) {
            known.push(value);
        }
    }
    if known.len() != before || redactor.is_none() {
        *redactor = Some(Redactor::new(known.iter().cloned()));
    }
}

pub fn withheld_values() -> Vec<String> {
    WITHHELD.lock_recover().0.clone()
}

pub fn secret_setting(name: &str) -> bool {
    name.starts_with("WHELK_")
        && ["TOKEN", "KEY", "SECRET", "PASSWORD"]
            .iter()
            .any(|word| name.contains(word))
}

pub fn withhold_secret_settings(vars: impl IntoIterator<Item = (String, String)>) {
    withhold(
        vars.into_iter()
            .filter(|(name, _)| secret_setting(name))
            .map(|(_, value)| value),
    );
}

fn clean(text: &str) -> String {
    let masked = match &WITHHELD.lock_recover().1 {
        Some(redactor) => redactor.mask_text(text),
        None => text.to_string(),
    };
    whelk_core::session_archive::scrub_secrets(&masked)
}

fn format() -> Format {
    *FORMAT.get().unwrap_or(&Format::Text)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0)
}

fn line(line: &Line, format: Format) -> String {
    match format {
        Format::Text => line.text(0),
        Format::Json => line.json(),
    }
}

fn write(record: &Line) {
    eprintln!("{}", line(record, format()));
}

fn summary(text: Option<String>) {
    if let Some(text) = text {
        write(&whelk_core::server_log::plain(now_ms(), Level::Info, &text));
    }
}

static LEVEL: OnceLock<Level> = OnceLock::new();

pub fn resolve(args: &[String], env: Option<&str>) -> Level {
    if args
        .iter()
        .any(|a| a == "--verbose" || a == "-v" || a == "--debug")
    {
        return Level::Debug;
    }
    match env {
        Some(raw) if !raw.trim().is_empty() => Level::parse(raw).unwrap_or_else(|| {
            eprintln!(
                "{}",
                line(&whelk_core::server_log::plain(
                    now_ms(),
                    Level::Warn,
                    &format!("WHELK_SERVER_LOG=\"{raw}\" is not a level. Use error, warn, info or debug. Running at info.")
                ), Format::Text)
            );
            Level::Info
        }),
        _ => Level::Info,
    }
}

pub fn init(level: Level, format: Format) {
    let _ = LEVEL.set(level);
    let _ = FORMAT.set(format);
}

pub fn level() -> Level {
    *LEVEL.get().unwrap_or(&Level::Info)
}

pub fn enabled(level_of_line: Level) -> bool {
    level_of_line <= level()
}

pub fn emit(level_of_line: Level, message: &str) {
    let record = whelk_core::server_log::plain(now_ms(), level_of_line, &clean(message));
    let mut repeats = REPEATS.lock_recover();
    summary(repeats.get_or_insert_with(Repeats::default).interrupt());
    write(&record);
}

pub fn request(record: &Request) {
    if !enabled(record.level()) {
        return;
    }
    let mut record = record.clone();
    record.caller = clean(&record.caller);
    record.route = clean(&record.route);
    record.model = record.model.as_deref().map(clean);
    record.error = record.error.as_deref().map(clean);
    let now = now_ms();
    let line = whelk_core::server_log::request(now, &record);
    let mut repeats = REPEATS.lock_recover();
    if format() == Format::Text && record.level() == Level::Info {
        let (show, before) = repeats
            .get_or_insert_with(Repeats::default)
            .admit(&record.repeat_key(), now);
        summary(before);
        if show {
            write(&line);
        }
        return;
    }
    summary(repeats.get_or_insert_with(Repeats::default).interrupt());
    write(&line);
}

pub fn flush_repeats() {
    let mut repeats = REPEATS.lock_recover();
    summary(
        repeats
            .get_or_insert_with(Repeats::default)
            .expire(now_ms()),
    );
}

#[macro_export]
macro_rules! log_at {
    ($level:expr, $($arg:tt)*) => {
        if $crate::log::enabled($level) {
            $crate::log::emit($level, &format!($($arg)*));
        }
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Error, $($arg)*) };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Warn, $($arg)*) };
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Info, $($arg)*) };
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Debug, $($arg)*) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn info_is_the_default() {
        assert_eq!(resolve(&[], None), Level::Info);
        assert_eq!(resolve(&[], Some("")), Level::Info);
        assert_eq!(resolve(&[], Some("   ")), Level::Info);
    }

    #[test]
    fn the_environment_names_the_level() {
        assert_eq!(resolve(&[], Some("debug")), Level::Debug);
        assert_eq!(resolve(&[], Some("DEBUG")), Level::Debug);
        assert_eq!(resolve(&[], Some(" warn ")), Level::Warn);
        assert_eq!(resolve(&[], Some("warning")), Level::Warn);
        assert_eq!(resolve(&[], Some("error")), Level::Error);
    }

    #[test]
    fn an_unreadable_level_falls_back_to_info() {
        assert_eq!(resolve(&[], Some("trace")), Level::Info);
        assert_eq!(resolve(&[], Some("yes")), Level::Info);
        assert_eq!(Level::parse("trace"), None);
    }

    #[test]
    fn the_flag_wins_over_the_environment() {
        assert_eq!(resolve(&args(&["--verbose"]), Some("error")), Level::Debug);
        assert_eq!(resolve(&args(&["-v"]), None), Level::Debug);
        assert_eq!(resolve(&args(&["--debug"]), Some("warn")), Level::Debug);
    }

    #[test]
    fn a_flag_is_matched_whole() {
        assert_eq!(resolve(&args(&["--verbosely"]), None), Level::Info);
        assert_eq!(resolve(&args(&["/opt/-v/whelk-server"]), None), Level::Info);
    }

    #[test]
    fn a_level_enables_everything_above_it() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
        assert!(Level::Error <= Level::Info);
        assert!(Level::Debug > Level::Info);
    }

    #[test]
    fn a_withheld_value_and_a_bearer_never_reach_a_line() {
        withhold(["s3cret-relay-value".to_string()]);
        assert_eq!(
            clean("relay answered with s3cret-relay-value and Bearer abc123"),
            "relay answered with *** and Bearer [redacted]"
        );
    }

    #[test]
    fn a_secret_setting_is_found_by_its_name() {
        assert!(secret_setting("WHELK_SERVER_TOKEN"));
        assert!(secret_setting("WHELK_UPSTREAM_CLOUD_KEY"));
        assert!(secret_setting("WHELK_OAUTH_NOTION_CLIENT_SECRET"));
        assert!(!secret_setting("WHELK_SERVER_PORT"));
        assert!(!secret_setting("HOME"));
    }

    #[test]
    fn the_format_is_text_unless_json_is_named() {
        assert_eq!(resolve_format(None), Format::Text);
        assert_eq!(resolve_format(Some(" JSON ")), Format::Json);
        assert_eq!(resolve_format(Some("xml")), Format::Text);
    }
}
