use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;
const MINUTE: i64 = 60;

pub const SKIP_IF_LATE_SECS: i64 = 2 * HOUR;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum Cadence {
    Hourly { minute: u32 },
    Daily { minute_of_day: u32 },
    Weekdays { minute_of_day: u32 },
    Weekly { weekday: u32, minute_of_day: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habit {
    pub id: String,
    pub agent: String,
    pub prompt: String,
    pub cadence: Cadence,
    #[serde(default)]
    pub offset_minutes: i64,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<String>,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

fn iso_weekday(local: i64) -> u32 {
    let days = local.div_euclid(DAY);
    (((days + 3).rem_euclid(7)) + 1) as u32
}

fn start_of_local_day(local: i64) -> i64 {
    local.div_euclid(DAY) * DAY
}

impl Cadence {
    fn next_local(&self, local_now: i64) -> i64 {
        match self {
            Cadence::Hourly { minute } => {
                let minute = (*minute % 60) as i64;
                let top = local_now.div_euclid(HOUR) * HOUR + minute * MINUTE;
                if top > local_now {
                    top
                } else {
                    top + HOUR
                }
            }
            Cadence::Daily { minute_of_day } => {
                let at = start_of_local_day(local_now) + (*minute_of_day as i64) * MINUTE;
                if at > local_now {
                    at
                } else {
                    at + DAY
                }
            }
            Cadence::Weekdays { minute_of_day } => {
                let mut candidate =
                    start_of_local_day(local_now) + (*minute_of_day as i64) * MINUTE;
                if candidate <= local_now {
                    candidate += DAY;
                }
                while !(1..=5).contains(&iso_weekday(candidate)) {
                    candidate += DAY;
                }
                candidate
            }
            Cadence::Weekly {
                weekday,
                minute_of_day,
            } => {
                let target = (*weekday).clamp(1, 7);
                let mut candidate =
                    start_of_local_day(local_now) + (*minute_of_day as i64) * MINUTE;
                if candidate <= local_now {
                    candidate += DAY;
                }
                while iso_weekday(candidate) != target {
                    candidate += DAY;
                }
                candidate
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    NotYet,
    Run { scheduled: i64 },
    Skip { scheduled: i64 },
}

impl Habit {
    pub fn next_fire(&self, now: i64) -> i64 {
        let offset = self.offset_minutes * MINUTE;
        let local_now = now + offset;
        self.cadence.next_local(local_now) - offset
    }

    pub fn due(&self, now: i64) -> Due {
        if self.paused {
            return Due::NotYet;
        }
        let since = self
            .last_run_at
            .map(|t| t as i64)
            .unwrap_or(self.created_at as i64);
        let scheduled = self.next_fire(since);
        if scheduled > now {
            return Due::NotYet;
        }
        if now - scheduled > SKIP_IF_LATE_SECS {
            Due::Skip { scheduled }
        } else {
            Due::Run { scheduled }
        }
    }
}

fn home() -> PathBuf {
    std::env::var("HOME")
        .ok()
        .filter(|home| !home.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn file_for(agent: &str) -> PathBuf {
    home()
        .join(".whelk")
        .join("agents")
        .join(agent)
        .join("habits.json")
}

pub fn list(agent: &str) -> Vec<Habit> {
    list_at(&file_for(agent))
}

pub fn list_at(file: &Path) -> Vec<Habit> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_at(file: &Path, habits: &[Habit]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(habits).map_err(|e| e.to_string())?;
    std::fs::write(file, text).map_err(|e| e.to_string())
}

fn slug_id(prompt: &str, existing: &[Habit]) -> String {
    let base: String = prompt
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    let base = if base.is_empty() {
        "habit".to_string()
    } else {
        base
    };
    if !existing.iter().any(|h| h.id == base) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}-{n}");
        if !existing.iter().any(|h| h.id == candidate) {
            return candidate;
        }
        n += 1;
    }
}

pub fn create(
    agent: &str,
    prompt: &str,
    cadence: Cadence,
    offset_minutes: i64,
) -> Result<Habit, String> {
    create_at(&file_for(agent), agent, prompt, cadence, offset_minutes)
}

pub fn create_at(
    file: &Path,
    agent: &str,
    prompt: &str,
    cadence: Cadence,
    offset_minutes: i64,
) -> Result<Habit, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("say what the habit must do. The prompt cannot be empty.".to_string());
    }
    let mut habits = list_at(file);
    let habit = Habit {
        id: slug_id(prompt, &habits),
        agent: agent.to_string(),
        prompt: prompt.to_string(),
        cadence,
        offset_minutes,
        paused: false,
        created_at: now_secs() as u64,
        last_run_at: None,
        last_outcome: None,
    };
    habits.push(habit.clone());
    save_at(file, &habits)?;
    Ok(habit)
}

pub fn set_paused(agent: &str, id: &str, paused: bool) -> Result<Habit, String> {
    update_at(&file_for(agent), id, |h| h.paused = paused)
}

pub fn record_run(agent: &str, id: &str, at: u64, outcome: &str) {
    let _ = update_at(&file_for(agent), id, |h| {
        h.last_run_at = Some(at);
        h.last_outcome = Some(outcome.to_string());
    });
}

pub fn update_at(file: &Path, id: &str, change: impl FnOnce(&mut Habit)) -> Result<Habit, String> {
    let mut habits = list_at(file);
    let Some(habit) = habits.iter_mut().find(|h| h.id == id) else {
        return Err(format!("no habit has the id {id:?}."));
    };
    change(habit);
    let updated = habit.clone();
    save_at(file, &habits)?;
    Ok(updated)
}

pub fn forget(agent: &str, id: &str) -> Result<(), String> {
    forget_at(&file_for(agent), id)
}

pub fn forget_at(file: &Path, id: &str) -> Result<(), String> {
    let mut habits = list_at(file);
    let before = habits.len();
    habits.retain(|h| h.id != id);
    if habits.len() == before {
        return Err(format!("no habit has the id {id:?}."));
    }
    save_at(file, &habits)
}

const SCAN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);
const RUN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

pub async fn run_scanner(state: std::sync::Arc<crate::http::AppState>) {
    let mut tick = tokio::time::interval(SCAN_INTERVAL);
    loop {
        tick.tick().await;
        let now = now_secs();
        for agent in crate::agents::list() {
            for habit in list(&agent.id) {
                match habit.due(now) {
                    Due::NotYet => {}
                    Due::Skip { .. } => {
                        record_run(&agent.id, &habit.id, now as u64, "skipped");
                    }
                    Due::Run { .. } => {
                        let outcome = fire(&state, &agent, &habit).await;
                        record_run(&agent.id, &habit.id, now_secs() as u64, outcome);
                    }
                }
            }
        }
    }
}

fn habit_prompt(habit: &Habit) -> String {
    format!(
        "This is your scheduled habit. {}\n\nWork on it now. If there is something the person must \
         see, post a short message. If there is nothing worth reporting, end your turn without a \
         message.",
        habit.prompt
    )
}

pub async fn fire(
    state: &std::sync::Arc<crate::http::AppState>,
    agent: &crate::agents::Agent,
    habit: &Habit,
) -> &'static str {
    let session = match crate::http::ensure_agent_conversation(state, agent) {
        Ok(session) => session,
        Err(_) => return "failed",
    };
    let before = session.final_answer();
    if !session.enqueue(habit_prompt(habit)) {
        return "failed";
    }
    let deadline = tokio::time::Instant::now() + RUN_DEADLINE;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    while session.turn_active() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    let after = session.final_answer();
    let found = after.as_ref().is_some_and(|a| Some(a) != before.as_ref());
    if found {
        if let Some(wake) = session.wake.as_ref() {
            wake(crate::session::REAP_GRACE.as_secs());
        }
        "posted"
    } else {
        "quiet"
    }
}

pub const TOOL: &str = "schedule_habit";

pub fn owns(name: &str) -> bool {
    name == TOOL
}

pub fn tool_json() -> serde_json::Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": "Set up a recurring habit for yourself. A habit runs on the server, on a schedule, even while every app is closed, and posts a finding to this conversation. Use it when the person asks you to do something on a schedule, for example \"every morning at 8, tell me what is due\".",
            "parameters": {
                "type": "object",
                "properties": {
                    "prompt": { "type": "string", "description": "what to do on each run" },
                    "every": {
                        "type": "string",
                        "enum": ["hourly", "daily", "weekdays", "weekly"],
                        "description": "how often the habit runs"
                    },
                    "hour": { "type": "integer", "description": "the hour of the day, 0 to 23, in the person's time zone (not used for hourly)" },
                    "minute": { "type": "integer", "description": "the minute, 0 to 59" },
                    "weekday": { "type": "integer", "description": "for weekly: 1 is Monday through 7 is Sunday" }
                },
                "required": ["prompt", "every"]
            }
        }
    })
}

pub fn run(
    session: &crate::session::Session,
    _name: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    let Some(agent) = session.agent_id() else {
        return Err("this conversation has no agent, so it cannot keep a habit.".to_string());
    };
    let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
    let hour = args
        .get("hour")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(23) as u32;
    let minute = args
        .get("minute")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(59) as u32;
    let minute_of_day = hour * 60 + minute;
    let cadence = match args.get("every").and_then(|v| v.as_str()).unwrap_or("") {
        "hourly" => Cadence::Hourly { minute },
        "daily" => Cadence::Daily { minute_of_day },
        "weekdays" => Cadence::Weekdays { minute_of_day },
        "weekly" => {
            let weekday = args
                .get("weekday")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .clamp(1, 7) as u32;
            Cadence::Weekly {
                weekday,
                minute_of_day,
            }
        }
        other => {
            return Err(format!(
                "`every` must be hourly, daily, weekdays or weekly, not {other:?}."
            ))
        }
    };
    let habit = create(&agent, prompt, cadence, session.timezone_offset())?;
    Ok(format!(
        "Set the habit {:?}. It runs on the server and posts here.",
        habit.id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_fires_at_the_next_local_occurrence() {
        // 1970-01-01 00:00 UTC, offset 0. Daily at 08:00 => 8h later.
        let habit = Habit {
            id: "x".into(),
            agent: "tuck".into(),
            prompt: "p".into(),
            cadence: Cadence::Daily {
                minute_of_day: 8 * 60,
            },
            offset_minutes: 0,
            paused: false,
            created_at: 0,
            last_run_at: None,
            last_outcome: None,
        };
        assert_eq!(habit.next_fire(0), 8 * HOUR);
        // After 08:00, it rolls to the next day.
        assert_eq!(habit.next_fire(8 * HOUR), 8 * HOUR + DAY);
    }

    #[test]
    fn an_offset_moves_the_local_wall_clock() {
        // offset -60 (one hour behind UTC). Local 08:00 is 09:00 UTC.
        let habit = Habit {
            id: "x".into(),
            agent: "tuck".into(),
            prompt: "p".into(),
            cadence: Cadence::Daily {
                minute_of_day: 8 * 60,
            },
            offset_minutes: -60,
            paused: false,
            created_at: 0,
            last_run_at: None,
            last_outcome: None,
        };
        assert_eq!(habit.next_fire(0), 9 * HOUR);
    }

    #[test]
    fn weekdays_skip_the_weekend() {
        // 1970-01-01 is Thursday. Saturday is day 2, Sunday day 3, Monday day 4.
        let habit = Habit {
            id: "x".into(),
            agent: "tuck".into(),
            prompt: "p".into(),
            cadence: Cadence::Weekdays { minute_of_day: 0 },
            offset_minutes: 0,
            paused: false,
            created_at: 0,
            last_run_at: None,
            last_outcome: None,
        };
        // Friday 00:00 is day 1. From Friday 00:01 the next weekday run is Monday (day 4).
        let friday_one_minute = DAY + MINUTE;
        assert_eq!(habit.next_fire(friday_one_minute), 4 * DAY);
    }

    #[test]
    fn hourly_fires_at_the_minute_each_hour() {
        let habit = Habit {
            id: "x".into(),
            agent: "tuck".into(),
            prompt: "p".into(),
            cadence: Cadence::Hourly { minute: 30 },
            offset_minutes: 0,
            paused: false,
            created_at: 0,
            last_run_at: None,
            last_outcome: None,
        };
        assert_eq!(habit.next_fire(0), 30 * MINUTE);
        assert_eq!(habit.next_fire(30 * MINUTE), 90 * MINUTE);
    }

    fn daily(offset: i64, last_run: Option<u64>) -> Habit {
        Habit {
            id: "x".into(),
            agent: "tuck".into(),
            prompt: "p".into(),
            cadence: Cadence::Daily {
                minute_of_day: 8 * 60,
            },
            offset_minutes: offset,
            paused: false,
            created_at: 0,
            last_run_at: last_run,
            last_outcome: None,
        }
    }

    #[test]
    fn due_runs_on_time_skips_when_more_than_two_hours_late_and_waits_otherwise() {
        let habit = daily(0, None);
        // Scheduled fire from created_at 0 is 08:00 (28800).
        assert_eq!(
            habit.due(8 * HOUR + 60),
            Due::Run {
                scheduled: 8 * HOUR
            }
        );
        assert_eq!(
            habit.due(8 * HOUR + SKIP_IF_LATE_SECS + 60),
            Due::Skip {
                scheduled: 8 * HOUR
            }
        );
        assert_eq!(habit.due(7 * HOUR), Due::NotYet);
    }

    #[test]
    fn a_paused_habit_is_never_due() {
        let mut habit = daily(0, None);
        habit.paused = true;
        assert_eq!(habit.due(100 * DAY), Due::NotYet);
    }

    #[test]
    fn create_list_and_forget_round_trip() {
        let file = std::env::temp_dir().join(format!("whelk-habits-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let made = create_at(
            &file,
            "tuck",
            "Say what is due",
            Cadence::Daily { minute_of_day: 480 },
            0,
        )
        .unwrap();
        assert_eq!(list_at(&file).len(), 1);
        update_at(&file, &made.id, |h| h.paused = true).unwrap();
        assert!(list_at(&file)[0].paused);
        forget_at(&file, &made.id).unwrap();
        assert!(list_at(&file).is_empty());
        let _ = std::fs::remove_file(&file);
    }
}
