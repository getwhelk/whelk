use serde_json::{json, Value};

use crate::connector_setup::{parse_memory_entries, MemoryEntry};
use crate::{delete, get, post_reading_refusals, probe_agent, put_reading_refusals, HubStreamEnd};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub mascot: String,
    pub soul: String,
    pub workspaces: Vec<String>,
    pub route: Option<String>,
    pub rung: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cadence {
    pub every: String,
    pub minute: Option<u32>,
    pub minute_of_day: Option<u32>,
    pub weekday: Option<u32>,
}

impl Cadence {
    pub fn line(&self) -> &'static str {
        match self.every.as_str() {
            "hourly" => "Every hour",
            "daily" => "Every day",
            "weekdays" => "Every weekday",
            "weekly" => "Every week",
            _ => "On a schedule",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Habit {
    pub id: String,
    pub agent: String,
    pub prompt: String,
    pub cadence: Cadence,
    pub offset_minutes: i64,
    pub paused: bool,
    pub created_at: u64,
    pub last_run_at: Option<u64>,
    pub last_outcome: Option<String>,
}

impl Habit {
    pub fn outcome_line(&self) -> Option<&'static str> {
        match self.last_outcome.as_deref() {
            Some("posted") => Some("Last run: posted a finding"),
            Some("quiet") => Some("Last run: nothing to report"),
            Some("skipped") => Some("Last run: skipped"),
            Some("failed") => Some("Last run: failed"),
            _ => None,
        }
    }
}

fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn opt_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_agent(value: &Value) -> Option<Agent> {
    Some(Agent {
        id: value.get("id").and_then(Value::as_str)?.to_string(),
        name: string(value, "name"),
        mascot: string(value, "mascot"),
        soul: string(value, "soul"),
        workspaces: value
            .get("workspaces")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        route: opt_string(value, "route"),
        rung: opt_string(value, "rung"),
        created_at: value.get("created_at").and_then(Value::as_u64).unwrap_or(0),
        updated_at: value.get("updated_at").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn parse_cadence(value: &Value) -> Cadence {
    Cadence {
        every: string(value, "every"),
        minute: value
            .get("minute")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        minute_of_day: value
            .get("minute_of_day")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        weekday: value
            .get("weekday")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
    }
}

fn parse_habit(value: &Value) -> Option<Habit> {
    Some(Habit {
        id: value.get("id").and_then(Value::as_str)?.to_string(),
        agent: string(value, "agent"),
        prompt: string(value, "prompt"),
        cadence: parse_cadence(value.get("cadence").unwrap_or(&Value::Null)),
        offset_minutes: value
            .get("offset_minutes")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        paused: value
            .get("paused")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        created_at: value.get("created_at").and_then(Value::as_u64).unwrap_or(0),
        last_run_at: value.get("last_run_at").and_then(Value::as_u64),
        last_outcome: opt_string(value, "last_outcome"),
    })
}

fn unreadable(detail: impl Into<String>) -> HubStreamEnd {
    HubStreamEnd::Unreachable {
        detail: detail.into(),
    }
}

pub fn parse_agents(body: &str) -> Vec<Agent> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("agents").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(parse_agent)
        .collect()
}

pub fn parse_habits(body: &str) -> Vec<Habit> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("habits").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(parse_habit)
        .collect()
}

pub fn agents(base_url: &str, token: Option<&str>) -> Result<Vec<Agent>, HubStreamEnd> {
    Ok(parse_agents(&get(
        &probe_agent(),
        base_url,
        token,
        "agents",
    )?))
}

pub fn create_agent(
    base_url: &str,
    token: Option<&str>,
    name: &str,
    mascot: &str,
    soul: &str,
) -> Result<Agent, HubStreamEnd> {
    let value = post_reading_refusals(
        base_url,
        token,
        "agents",
        &json!({ "name": name, "mascot": mascot, "soul": soul }),
    )?;
    parse_agent(&value).ok_or_else(|| unreadable("the server did not return the new agent"))
}

pub fn update_soul(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    soul: &str,
) -> Result<Agent, HubStreamEnd> {
    let value = put_reading_refusals(
        base_url,
        token,
        &format!("agents/{id}"),
        &json!({ "soul": soul }),
    )?;
    parse_agent(&value).ok_or_else(|| unreadable("the server did not return the agent"))
}

pub fn forget_agent(base_url: &str, token: Option<&str>, id: &str) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("agents/{id}"))
}

pub fn open_conversation(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<String, HubStreamEnd> {
    let value = post_reading_refusals(
        base_url,
        token,
        &format!("agents/{id}/conversation"),
        &json!({}),
    )?;
    value
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| unreadable("the server did not return a session"))
}

pub fn agent_memory(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<Vec<MemoryEntry>, HubStreamEnd> {
    Ok(parse_memory_entries(&get(
        &probe_agent(),
        base_url,
        token,
        &format!("agents/{id}/memory"),
    )?))
}

pub fn add_memory(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    text: &str,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(
        base_url,
        token,
        &format!("agents/{id}/memory"),
        &json!({ "text": text }),
    )
    .map(|_| ())
}

pub fn forget_memory(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    entry: u64,
) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("agents/{id}/memory/{entry}"))
}

pub fn habits(base_url: &str, token: Option<&str>, id: &str) -> Result<Vec<Habit>, HubStreamEnd> {
    Ok(parse_habits(&get(
        &probe_agent(),
        base_url,
        token,
        &format!("agents/{id}/habits"),
    )?))
}

pub fn pause_habit(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    habit: &str,
    paused: bool,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(
        base_url,
        token,
        &format!("agents/{id}/habits/{habit}/pause"),
        &json!({ "paused": paused }),
    )
    .map(|_| ())
}

pub fn run_habit(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    habit: &str,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(
        base_url,
        token,
        &format!("agents/{id}/habits/{habit}/run"),
        &json!({}),
    )
    .map(|_| ())
}

pub fn forget_habit(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    habit: &str,
) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("agents/{id}/habits/{habit}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_decode_with_defaults() {
        let body = r#"{"agents":[
            {"id":"tuck","name":"Tuck","mascot":"crab","soul":"Be careful.","workspaces":["/w"],
             "created_at":1,"updated_at":2},
            {"id":"scout","name":"Scout"}
        ]}"#;
        let agents = parse_agents(body);
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].mascot, "crab");
        assert_eq!(agents[0].workspaces, vec!["/w".to_string()]);
        assert_eq!(agents[1].soul, "");
    }

    #[test]
    fn a_habit_reads_its_cadence_line_and_outcome() {
        let body = r#"{"habits":[
            {"id":"m","agent":"tuck","prompt":"what is due",
             "cadence":{"every":"daily","minute_of_day":480},"offset_minutes":-60,
             "paused":false,"created_at":1,"last_run_at":2,"last_outcome":"posted"}
        ]}"#;
        let habits = parse_habits(body);
        assert_eq!(habits[0].cadence.line(), "Every day");
        assert_eq!(habits[0].cadence.minute_of_day, Some(480));
        assert_eq!(habits[0].outcome_line(), Some("Last run: posted a finding"));
    }

    #[test]
    fn the_agent_list_reads_back_from_the_server() {
        use crate::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/agents") => Answer::ok(json!({
                "agents": [{"id": "tuck", "name": "Tuck", "mascot": "crab"}]
            })),
            _ => Answer::ok(json!({})),
        });
        let listed = agents(hub.base_url(), None).expect("the list is read back");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "tuck");
        assert_eq!(listed[0].mascot, "crab");
    }

    #[test]
    fn a_habit_pauses_and_resumes_and_both_booleans_reach_the_server() {
        use crate::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("POST", "/agents/tuck/habits/morning/pause") => {
                let paused = seen.json()["paused"].as_bool().unwrap_or(false);
                Answer::ok(json!({
                    "id": "morning", "agent": "tuck", "prompt": "p",
                    "cadence": {"every": "daily"}, "paused": paused
                }))
            }
            _ => Answer::ok(json!({})),
        });
        assert!(pause_habit(hub.base_url(), None, "tuck", "morning", true).is_ok());
        assert!(pause_habit(hub.base_url(), None, "tuck", "morning", false).is_ok());
        let sent: Vec<bool> = hub
            .seen()
            .iter()
            .filter(|seen| seen.route() == "/agents/tuck/habits/morning/pause")
            .map(|seen| seen.json()["paused"].as_bool().expect("a boolean"))
            .collect();
        assert_eq!(
            sent,
            vec![true, false],
            "pause and resume both reach the server"
        );
    }

    #[test]
    fn memory_is_added_with_its_text_and_forgotten_by_entry() {
        use crate::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("POST", "/agents/tuck/memory") => Answer::ok(json!({"ok": true})),
            ("DELETE", "/agents/tuck/memory/7") => Answer::ok(json!({"removed": [7]})),
            _ => Answer::ok(json!({})),
        });
        assert!(add_memory(hub.base_url(), None, "tuck", "remember this").is_ok());
        assert!(forget_memory(hub.base_url(), None, "tuck", 7).is_ok());
        let added = hub
            .seen()
            .into_iter()
            .find(|seen| seen.method == "POST" && seen.route() == "/agents/tuck/memory")
            .expect("the memory is added");
        assert_eq!(added.json()["text"], "remember this");
        assert!(
            hub.seen()
                .iter()
                .any(|seen| seen.method == "DELETE" && seen.route() == "/agents/tuck/memory/7"),
            "the entry is forgotten by its id"
        );
    }
}
