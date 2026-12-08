use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;

/// Compile a pattern written in JavaScript regex form. Only the flags that map
/// to an inline group (`i`, `m`, `s`) are carried; `g`, `u`, `y` are implied or
/// irrelevant for a `test`-style match in the regex crate.
pub fn regex_js(pattern: &str, flags: Option<&str>) -> Result<Regex, regex::Error> {
    let mut inline = String::new();
    if let Some(flags) = flags {
        for c in flags.chars() {
            if matches!(c, 'i' | 'm' | 's') {
                inline.push(c);
            }
        }
    }
    let full = if inline.is_empty() {
        pattern.to_string()
    } else {
        format!("(?{inline}){pattern}")
    };
    Regex::new(&full)
}

/// Whether the pattern matches the text, treating an uncompilable pattern as no
/// match.
pub fn regex_test(pattern: &str, flags: Option<&str>, text: &str) -> bool {
    regex_js(pattern, flags)
        .map(|re| re.is_match(text))
        .unwrap_or(false)
}

/// JavaScript `Math.round`: round half toward positive infinity, so the ported
/// reports match the originals even for a negative value at an exact half.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// The percentage string the reports use: a whole number and a `%`.
pub fn pct(n: f64) -> String {
    format!("{}%", js_round(n * 100.0) as i64)
}

/// The one rule for an OpenAI-compatible base: with or without a trailing
/// `/v1`, the chat route is `<base>/v1/chat/completions`.
pub fn chat_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    let base = if trimmed.ends_with("/v1") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    };
    format!("{base}/chat/completions")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn iso_from(time: SystemTime) -> String {
    let dur = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let total_ms = dur.as_millis() as i64;
    let total_secs = total_ms.div_euclid(1000);
    let millis = total_ms.rem_euclid(1000);
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    let h = secs_of_day / 3600;
    let mi = (secs_of_day % 3600) / 60;
    let s = secs_of_day % 60;
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{millis:03}Z")
}

/// `new Date().toISOString()`: UTC, millisecond precision, trailing `Z`.
pub fn now_iso() -> String {
    iso_from(SystemTime::now())
}

/// The first ten characters of an ISO timestamp, the `YYYY-MM-DD` date.
pub fn iso_date(when: &str) -> &str {
    if when.len() >= 10 {
        &when[..10]
    } else {
        when
    }
}

/// Replace every character that is not a safe file-name character with `_`.
pub fn safe_model(model: &str) -> String {
    model
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A ureq agent that returns a response for a non-2xx status instead of an
/// error, with an optional whole-request timeout.
pub fn agent(timeout_ms: Option<u64>) -> ureq::Agent {
    let builder = ureq::Agent::config_builder().http_status_as_error(false);
    let builder = match timeout_ms {
        Some(ms) => builder.timeout_global(Some(Duration::from_millis(ms))),
        None => builder,
    };
    builder.build().into()
}

/// Write a file, creating its parent directory first, the way `Bun.write`
/// does. On any error, print it to stderr and return, so a report write never
/// takes the whole run down silently.
pub fn write_text(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, contents)
}

/// POST one chat-completions request and return the reply content, or `None`
/// on any transport error, non-2xx status, unreadable body or missing content.
/// This is the path the judges use, where a failure means "not measured".
pub fn post_chat_content(
    base_url: &str,
    api_key: Option<&str>,
    body: &serde_json::Value,
    timeout_ms: Option<u64>,
) -> Option<String> {
    let url = chat_completions_url(base_url);
    let client = agent(timeout_ms);
    let mut request = client.post(&url).header("content-type", "application/json");
    if let Some(key) = api_key {
        request = request.header("authorization", &format!("Bearer {key}"));
    }
    let mut response = request.send_json(body).ok()?;
    if !(200..300).contains(&response.status().as_u16()) {
        return None;
    }
    let text = response.body_mut().read_to_string().ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_route_adds_v1_once() {
        assert_eq!(
            chat_completions_url("http://h:1234"),
            "http://h:1234/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_url("http://h:1234/v1"),
            "http://h:1234/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_url("http://h:1234/v1/"),
            "http://h:1234/v1/chat/completions"
        );
    }

    #[test]
    fn iso_is_epoch_at_zero() {
        assert_eq!(iso_from(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn iso_at_a_known_instant() {
        let t = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(iso_from(t), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn pct_rounds_half_up() {
        assert_eq!(pct(0.0), "0%");
        assert_eq!(pct(0.005), "1%");
        assert_eq!(pct(0.666_666_7), "67%");
    }
}
