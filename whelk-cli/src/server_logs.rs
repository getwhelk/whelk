use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use whelk_core::server_log::{parse, parse_since, Level, Line};

const SHOWN: usize = 200;
const READ_BACK: &str = "5000";

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub level: Level,
    pub since_ms: Option<i64>,
    pub grep: Option<String>,
    pub json: bool,
}

impl Filter {
    pub fn from_options(
        level: Option<&str>,
        since: Option<&str>,
        grep: Option<&str>,
        json: bool,
        now_ms: i64,
    ) -> Result<Filter, String> {
        let level = match level {
            None => Level::Debug,
            Some(raw) => Level::parse(raw).ok_or_else(|| {
                format!("--level takes error, warn, info or debug. `{raw}` is none of them.")
            })?,
        };
        let since_ms = since.map(|raw| parse_since(raw, now_ms)).transpose()?;
        Ok(Filter {
            level,
            since_ms,
            grep: grep.map(str::to_lowercase).filter(|it| !it.is_empty()),
            json,
        })
    }

    pub fn keeps(&self, line: &Line, offset_minutes: i32) -> bool {
        if line.level > self.level {
            return false;
        }
        if let Some(since) = self.since_ms {
            if line.time_ms.is_none_or(|at| at < since) {
                return false;
            }
        }
        match &self.grep {
            Some(needle) => self
                .render(line, offset_minutes)
                .to_lowercase()
                .contains(needle),
            None => true,
        }
    }

    pub fn render(&self, line: &Line, offset_minutes: i32) -> String {
        if self.json {
            line.json()
        } else {
            line.text(offset_minutes)
        }
    }
}

pub enum Source {
    File(std::path::PathBuf),
    Journal(&'static str),
}

impl Source {
    fn command(&self, follow: bool, everything: bool) -> Command {
        let back = if everything && !follow {
            "all"
        } else {
            READ_BACK
        };
        match self {
            Source::File(path) => {
                let mut command = Command::new("tail");
                if follow {
                    command.arg("-F");
                }
                if back == "all" {
                    command.args(["-n", "+1"]);
                } else {
                    command.args(["-n", back]);
                }
                command.arg(path);
                command
            }
            Source::Journal(unit) => {
                let mut command = Command::new("journalctl");
                command.args(["--user", "-u", unit, "-o", "cat", "--no-pager"]);
                if follow {
                    command.arg("-f");
                }
                if back != "all" {
                    command.args(["-n", back]);
                }
                command
            }
        }
    }
}

pub fn show(source: Source, follow: bool, filter: &Filter) -> Result<(), String> {
    let offset = local_offset_minutes();
    let mut child = source
        .command(follow, filter.since_ms.is_some())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|why| format!("Could not read the service log: {why}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or("The log reader gave no output to read.")?;
    let kept = BufReader::new(stdout)
        .lines()
        .map_while(Result::ok)
        .filter_map(|raw| parse(&raw))
        .filter(|line| filter.keeps(line, offset));
    if follow {
        for line in kept {
            println!("{}", filter.render(&line, offset));
        }
    } else {
        let lines: Vec<Line> = kept.collect();
        let start = lines.len().saturating_sub(SHOWN);
        for line in &lines[start..] {
            println!("{}", filter.render(line, offset));
        }
    }
    let _ = child.wait();
    Ok(())
}

fn local_offset_minutes() -> i32 {
    Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .and_then(|out| offset_from(String::from_utf8_lossy(&out.stdout).trim()))
        .unwrap_or(0)
}

fn offset_from(text: &str) -> Option<i32> {
    if text.len() != 5 {
        return None;
    }
    let sign = match text.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hours = text.get(1..3)?.parse::<i32>().ok()?;
    let minutes = text.get(3..5)?.parse::<i32>().ok()?;
    Some(sign * (hours * 60 + minutes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        parse(text).unwrap()
    }

    #[test]
    fn the_level_keeps_that_level_and_worse() {
        let filter = Filter::from_options(Some("warn"), None, None, false, 0).unwrap();
        assert!(filter.keeps(&line("2026-10-04T16:00:00.000Z error  a"), 0));
        assert!(filter.keeps(&line("2026-10-04T16:00:00.000Z warn  a"), 0));
        assert!(!filter.keeps(&line("2026-10-04T16:00:00.000Z info  a"), 0));
        assert!(Filter::from_options(Some("loud"), None, None, false, 0)
            .unwrap_err()
            .contains("`loud`"));
    }

    #[test]
    fn since_drops_older_lines_and_lines_with_no_time() {
        let now = whelk_core::server_log::parse_time("2026-10-04T16:00:00.000Z").unwrap();
        let filter = Filter::from_options(None, Some("10m"), None, false, now).unwrap();
        assert!(filter.keeps(&line("2026-10-04T15:55:00.000Z info  recent"), 0));
        assert!(!filter.keeps(&line("2026-10-04T15:40:00.000Z info  old"), 0));
        assert!(!filter.keeps(&line("Whelk Server: info: before times"), 0));
    }

    #[test]
    fn grep_matches_the_shown_line_whatever_its_case() {
        let filter =
            Filter::from_options(None, None, Some("PARTNER:scriptorium"), false, 0).unwrap();
        assert!(filter.keeps(
            &line("2026-10-04T16:00:00.000Z info  partner:scriptorium POST /v1/chat/completions 200 9ms"),
            0
        ));
        assert!(!filter.keeps(
            &line("2026-10-04T16:00:00.000Z info  operator GET /app 200 1ms"),
            0
        ));
    }

    #[test]
    fn a_line_is_shown_in_the_local_zone_or_as_json() {
        let shown = line("2026-10-04T16:00:00.000Z info  operator GET /app 200 1ms");
        let text = Filter::from_options(None, None, None, false, 0).unwrap();
        assert_eq!(
            text.render(&shown, -420),
            "2026-10-04T09:00:00.000-07:00 info  operator GET /app 200 1ms"
        );
        let json = Filter::from_options(None, None, None, true, 0).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json.render(&shown, -420)).unwrap();
        assert_eq!(value["time"], "2026-10-04T16:00:00.000Z");
        assert_eq!(value["msg"], "operator GET /app 200 1ms");
    }

    #[test]
    fn the_zone_offset_reads_the_form_date_prints() {
        assert_eq!(offset_from("-0700"), Some(-420));
        assert_eq!(offset_from("+0530"), Some(330));
        assert_eq!(offset_from("UTC"), None);
    }
}
