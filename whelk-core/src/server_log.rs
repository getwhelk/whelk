use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    pub fn parse(raw: &str) -> Option<Level> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Level::Error),
            "warn" | "warning" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" | "verbose" => Some(Level::Debug),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    pub caller: String,
    pub method: String,
    pub route: String,
    pub status: u16,
    pub duration_ms: u64,
    pub ended: bool,
    pub model: Option<String>,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    pub ttft_ms: Option<u64>,
    pub error: Option<String>,
}

impl Request {
    pub fn level(&self) -> Level {
        match self.status {
            500.. => Level::Error,
            400..=499 => Level::Warn,
            _ if !self.ended => Level::Warn,
            _ => Level::Info,
        }
    }

    pub fn sentence(&self) -> String {
        let mut line = format!(
            "{} {} {} {} {}ms",
            self.caller, self.method, self.route, self.status, self.duration_ms
        );
        if let Some(model) = &self.model {
            line.push_str(&format!(" model={model}"));
        }
        if let Some(tokens) = self.tokens_in {
            line.push_str(&format!(" in={tokens}"));
        }
        if let Some(tokens) = self.tokens_out {
            line.push_str(&format!(" out={tokens}"));
        }
        if let Some(ttft) = self.ttft_ms {
            line.push_str(&format!(" ttft={ttft}ms"));
        }
        if !self.ended {
            line.push_str(" (the caller closed the connection before the answer ended)");
        }
        if let Some(error) = &self.error {
            line.push_str(&format!(": {error}"));
        }
        line
    }

    pub fn repeat_key(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.caller,
            self.method,
            self.route,
            self.status,
            self.model.as_deref().unwrap_or("")
        )
    }

    fn fields(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("kind".into(), json!("request"));
        fields.insert("caller".into(), json!(self.caller));
        fields.insert("method".into(), json!(self.method));
        fields.insert("route".into(), json!(self.route));
        fields.insert("status".into(), json!(self.status));
        fields.insert("duration_ms".into(), json!(self.duration_ms));
        fields.insert("ended".into(), json!(self.ended));
        let optional = [
            ("model", self.model.clone().map(Value::from)),
            ("tokens_in", self.tokens_in.map(Value::from)),
            ("tokens_out", self.tokens_out.map(Value::from)),
            ("ttft_ms", self.ttft_ms.map(Value::from)),
            ("error", self.error.clone().map(Value::from)),
        ];
        for (name, value) in optional {
            if let Some(value) = value {
                fields.insert(name.into(), value);
            }
        }
        fields
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub time_ms: Option<i64>,
    pub level: Level,
    pub message: String,
    pub request: Option<Value>,
}

impl Line {
    pub fn text(&self, offset_minutes: i32) -> String {
        let time = self
            .time_ms
            .map(|ms| rfc3339_millis(ms, offset_minutes))
            .unwrap_or_else(|| "-".repeat(4));
        format!("{time} {:<5} {}", self.level.label(), self.message)
    }

    pub fn json(&self) -> String {
        let mut object = match &self.request {
            Some(Value::Object(fields)) => fields.clone(),
            _ => Map::new(),
        };
        if let Some(ms) = self.time_ms {
            object.insert("time".into(), json!(rfc3339_millis(ms, 0)));
        }
        object.insert("level".into(), json!(self.level.label()));
        object.insert("msg".into(), json!(self.message));
        Value::Object(object).to_string()
    }
}

pub fn plain(time_ms: i64, level: Level, message: &str) -> Line {
    Line {
        time_ms: Some(time_ms),
        level,
        message: message.to_string(),
        request: None,
    }
}

pub fn request(time_ms: i64, record: &Request) -> Line {
    Line {
        time_ms: Some(time_ms),
        level: record.level(),
        message: record.sentence(),
        request: Some(Value::Object(record.fields())),
    }
}

pub fn parse(raw: &str) -> Option<Line> {
    let raw = raw.trim_end_matches(['\r', '\n']);
    if raw.trim().is_empty() {
        return None;
    }
    if raw.starts_with('{') {
        if let Ok(Value::Object(mut object)) = serde_json::from_str::<Value>(raw) {
            let time_ms = object
                .remove("time")
                .and_then(|time| time.as_str().and_then(parse_time));
            let level = object
                .remove("level")
                .and_then(|level| level.as_str().and_then(Level::parse))
                .unwrap_or(Level::Info);
            let message = object
                .remove("msg")
                .and_then(|msg| msg.as_str().map(str::to_string))
                .unwrap_or_default();
            let request = (!object.is_empty()).then_some(Value::Object(object));
            return Some(Line {
                time_ms,
                level,
                message,
                request,
            });
        }
    }
    if let Some(rest) = raw.strip_prefix("Whelk Server: ") {
        if let Some((label, message)) = rest.split_once(": ") {
            if let Some(level) = Level::parse(label) {
                return Some(untimed(level, message));
            }
        }
    }
    let mut words = raw.splitn(2, ' ');
    let first = words.next().unwrap_or_default();
    if let Some(time_ms) = parse_time(first) {
        let rest = words.next().unwrap_or_default().trim_start();
        let (label, message) = rest.split_once(' ').unwrap_or((rest, ""));
        if let Some(level) = Level::parse(label) {
            return Some(Line {
                time_ms: Some(time_ms),
                level,
                message: message.trim_start().to_string(),
                request: None,
            });
        }
    }
    Some(untimed(Level::Info, raw))
}

fn untimed(level: Level, message: &str) -> Line {
    Line {
        time_ms: None,
        level,
        message: message.to_string(),
        request: None,
    }
}

pub fn rfc3339_millis(ms: i64, offset_minutes: i32) -> String {
    let local = ms + i64::from(offset_minutes) * 60_000;
    let seconds = local.div_euclid(1_000);
    let millis = local.rem_euclid(1_000);
    let base = crate::brain::rfc3339_utc(seconds);
    let stamp = base.trim_end_matches('Z');
    let zone = if offset_minutes == 0 {
        "Z".to_string()
    } else {
        let sign = if offset_minutes < 0 { '-' } else { '+' };
        let minutes = offset_minutes.unsigned_abs();
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    };
    format!("{stamp}.{millis:03}{zone}")
}

pub fn parse_time(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[10] != b'T' {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut rest = &text[19..];
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        millis = format!("{digits:0<3}")[..3].parse::<i64>().ok()?;
        rest = &fraction[digits.len()..];
    }
    let offset_seconds = match rest {
        "Z" | "z" => 0,
        zone if zone.len() == 6 && (zone.starts_with('+') || zone.starts_with('-')) => {
            let hours = zone.get(1..3)?.parse::<i64>().ok()?;
            let minutes = zone.get(4..6)?.parse::<i64>().ok()?;
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            sign * (hours * 3_600 + minutes * 60)
        }
        _ => return None,
    };
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = if shifted >= 0 { shifted } else { shifted - 399 } / 400;
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some(seconds * 1_000 + millis)
}

pub fn parse_since(text: &str, now_ms: i64) -> Result<i64, String> {
    let text = text.trim();
    if let Some(at) = parse_time(text) {
        return Ok(at);
    }
    let unit = text.chars().last().unwrap_or(' ');
    let count = text[..text.len().saturating_sub(1)].parse::<i64>().ok();
    let span = match (count, unit) {
        (Some(count), 's') => count * 1_000,
        (Some(count), 'm') => count * 60_000,
        (Some(count), 'h') => count * 3_600_000,
        (Some(count), 'd') => count * 86_400_000,
        _ => {
            return Err(format!(
                "--since takes a span such as 30s, 10m, 2h or 1d, or a time such as 2026-10-04T09:00:00Z. `{text}` is neither."
            ))
        }
    };
    Ok(now_ms - span)
}

#[derive(Debug, Default)]
pub struct Repeats {
    key: Option<String>,
    count: u32,
    first_ms: i64,
    last_ms: i64,
}

pub const REPEAT_WINDOW_MS: i64 = 30_000;

impl Repeats {
    pub fn admit(&mut self, key: &str, now_ms: i64) -> (bool, Option<String>) {
        if self.key.as_deref() == Some(key) && now_ms - self.last_ms <= REPEAT_WINDOW_MS {
            if self.count == 0 {
                self.first_ms = now_ms;
            }
            self.count += 1;
            self.last_ms = now_ms;
            return (false, None);
        }
        let summary = self.summary();
        self.key = Some(key.to_string());
        self.count = 0;
        self.last_ms = now_ms;
        (true, summary)
    }

    pub fn interrupt(&mut self) -> Option<String> {
        let summary = self.summary();
        self.key = None;
        self.count = 0;
        summary
    }

    pub fn expire(&mut self, now_ms: i64) -> Option<String> {
        if self.count > 0 && now_ms - self.last_ms > REPEAT_WINDOW_MS {
            return self.interrupt();
        }
        None
    }

    fn summary(&self) -> Option<String> {
        (self.count > 0).then(|| {
            format!(
                "the request above repeated {} more time(s) in {}s",
                self.count,
                ((self.last_ms - self.first_ms) / 1_000).max(0)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inference() -> Request {
        Request {
            caller: "partner:scriptorium".into(),
            method: "POST".into(),
            route: "/v1/chat/completions".into(),
            status: 200,
            duration_ms: 812,
            ended: true,
            model: Some("lmstudio/qwen3".into()),
            tokens_in: Some(1200),
            tokens_out: Some(88),
            ttft_ms: Some(230),
            error: None,
        }
    }

    #[test]
    fn a_request_line_carries_its_caller_route_status_duration_and_inference_numbers() {
        assert_eq!(
            inference().sentence(),
            "partner:scriptorium POST /v1/chat/completions 200 812ms model=lmstudio/qwen3 in=1200 out=88 ttft=230ms"
        );
    }

    #[test]
    fn a_failure_is_warn_or_error_and_says_what_failed() {
        let mut refused = inference();
        refused.status = 403;
        refused.error = Some("This partner credential may call a/b, not c/d.".into());
        assert_eq!(refused.level(), Level::Warn);
        assert!(refused
            .sentence()
            .ends_with(": This partner credential may call a/b, not c/d."));
        refused.status = 502;
        assert_eq!(refused.level(), Level::Error);
        let mut dropped = inference();
        dropped.ended = false;
        assert_eq!(dropped.level(), Level::Warn);
    }

    #[test]
    fn a_text_line_and_a_json_line_parse_back_to_the_same_line() {
        let line = request(1_791_000_000_123, &inference());
        let text = line.text(0);
        assert!(
            text.starts_with("2026-10-03T04:00:00.123Z info  partner:scriptorium"),
            "{text}"
        );
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.time_ms, line.time_ms);
        assert_eq!(parsed.level, Level::Info);
        assert_eq!(parsed.message, line.message);
        let parsed = parse(&line.json()).unwrap();
        assert_eq!(parsed, line);
    }

    #[test]
    fn a_line_from_before_the_time_prefix_still_parses() {
        let parsed = parse("Whelk Server: warn: upstream a did not answer").unwrap();
        assert_eq!(parsed.time_ms, None);
        assert_eq!(parsed.level, Level::Warn);
        assert_eq!(parsed.message, "upstream a did not answer");
        assert_eq!(parse("some other text").unwrap().level, Level::Info);
        assert_eq!(parse("   "), None);
    }

    #[test]
    fn a_time_in_a_local_zone_is_the_same_instant() {
        let utc = parse_time("2026-10-04T16:00:00.500Z").unwrap();
        assert_eq!(parse_time("2026-10-04T09:00:00.500-07:00"), Some(utc));
        assert_eq!(rfc3339_millis(utc, -420), "2026-10-04T09:00:00.500-07:00");
        assert_eq!(rfc3339_millis(utc, 330), "2026-10-04T21:30:00.500+05:30");
        assert_eq!(parse_time("2026-10-04T16:00:00"), None);
        assert_eq!(parse_time("2026-13-04T16:00:00Z"), None);
    }

    #[test]
    fn since_takes_a_span_or_a_time() {
        let now = 10_000_000;
        assert_eq!(parse_since("30s", now), Ok(now - 30_000));
        assert_eq!(parse_since("10m", now), Ok(now - 600_000));
        assert_eq!(parse_since("2h", now), Ok(now - 7_200_000));
        assert_eq!(parse_since("1d", now), Ok(now - 86_400_000));
        assert_eq!(parse_since("1970-01-01T00:00:01Z", now), Ok(1_000));
        assert!(parse_since("yesterday", now)
            .unwrap_err()
            .contains("`yesterday`"));
    }

    #[test]
    fn a_run_of_identical_requests_is_one_line_and_a_count() {
        let mut repeats = Repeats::default();
        assert_eq!(repeats.admit("a", 0), (true, None));
        assert_eq!(repeats.admit("a", 1_000), (false, None));
        assert_eq!(repeats.admit("a", 5_000), (false, None));
        let (show, summary) = repeats.admit("b", 6_000);
        assert!(show);
        assert_eq!(
            summary.as_deref(),
            Some("the request above repeated 2 more time(s) in 4s")
        );
        assert_eq!(
            repeats.admit("b", 6_000 + REPEAT_WINDOW_MS + 1),
            (true, None)
        );
    }

    #[test]
    fn a_quiet_run_is_summed_up_once_the_window_passes() {
        let mut repeats = Repeats::default();
        repeats.admit("a", 0);
        repeats.admit("a", 1_000);
        assert_eq!(repeats.expire(2_000), None);
        assert!(repeats.expire(1_000 + REPEAT_WINDOW_MS + 1).is_some());
        assert_eq!(repeats.expire(1_000 + REPEAT_WINDOW_MS * 3), None);
        assert_eq!(
            repeats.admit("a", 1_000 + REPEAT_WINDOW_MS * 3),
            (true, None)
        );
    }
}
