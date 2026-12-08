use std::path::{Path, PathBuf};

use crate::approval::PolicyExt;

use serde::{Deserialize, Serialize};

const MAX_SOUL_BYTES: usize = 16 * 1024;
const MAX_NAME_BYTES: usize = 120;
const MAX_MASCOT_BYTES: usize = 40;

pub const DEFAULT_ID: &str = "tuck";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mascot: String,
    #[serde(default)]
    pub soul: String,
    #[serde(default)]
    pub workspaces: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rung: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Agent {
    fn seed(id: &str, name: &str, mascot: &str, soul: &str) -> Agent {
        let now = now_secs();
        Agent {
            id: id.to_string(),
            name: name.to_string(),
            mascot: mascot.to_string(),
            soul: soul.trim().to_string(),
            workspaces: Vec::new(),
            route: None,
            rung: None,
            created_at: now,
            updated_at: now,
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn home() -> PathBuf {
    std::env::var("HOME")
        .ok()
        .filter(|home| !home.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn dir() -> PathBuf {
    home().join(".whelk").join("agents")
}

fn file_for(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn list() -> Vec<Agent> {
    list_at(&dir())
}

pub fn list_at(dir: &Path) -> Vec<Agent> {
    let mut agents = read_dir(dir);
    if agents.is_empty() {
        let seeded = adopt_default(dir);
        agents.push(seeded);
    }
    agents.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    agents
}

fn read_dir(dir: &Path) -> Vec<Agent> {
    let mut agents = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return agents;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(agent) = serde_json::from_str::<Agent>(&text) {
                agents.push(agent);
            }
        }
    }
    agents
}

fn adopt_default(dir: &Path) -> Agent {
    let legacy = crate::standing_instructions::read();
    let agent = Agent::seed(DEFAULT_ID, "Tuck", "crab", &legacy);
    let _ = save_at(dir, &agent);
    if !legacy.is_empty() {
        let _ = std::fs::remove_file(crate::standing_instructions::path());
    }
    agent
}

pub fn get(id: &str) -> Option<Agent> {
    get_at(&dir(), id)
}

pub fn get_at(dir: &Path, id: &str) -> Option<Agent> {
    list_at(dir).into_iter().find(|a| a.id == id)
}

pub fn default_agent() -> Agent {
    get(DEFAULT_ID).unwrap_or_else(|| {
        list()
            .into_iter()
            .next()
            .unwrap_or_else(|| Agent::seed(DEFAULT_ID, "Tuck", "crab", ""))
    })
}

pub const CONVERSATION_PREFIX: &str = "agent";

pub fn conversation_owner(id: &str) -> String {
    format!("{CONVERSATION_PREFIX}:{id}")
}

pub fn memory_path(id: &str) -> std::path::PathBuf {
    if id == DEFAULT_ID {
        return whelk_connectors::MemoryConnector::default_path();
    }
    dir().join(id).join("memory.jsonl")
}

pub fn soul_for(id: Option<&str>) -> String {
    let dir = dir();
    let agent = match id {
        Some(id) => get_at(&dir, id),
        None => None,
    };
    agent
        .or_else(|| get_at(&dir, DEFAULT_ID))
        .map(|a| a.soul)
        .unwrap_or_default()
}

pub fn create(name: &str, mascot: &str, soul: &str) -> Result<Agent, String> {
    create_at(&dir(), name, mascot, soul)
}

pub fn create_at(dir: &Path, name: &str, mascot: &str, soul: &str) -> Result<Agent, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("name the agent. The name cannot be empty.".to_string());
    }
    let id = slug(name);
    if id.is_empty() {
        return Err(
            "the name has no letters or digits. Give the agent a name with letters.".to_string(),
        );
    }
    if get_at(dir, &id).is_some() {
        return Err(format!(
            "an agent named {name:?} already exists. Pick another name."
        ));
    }
    let mut agent = Agent::seed(&id, name, mascot, soul);
    validate(&mut agent)?;
    save_at(dir, &agent)?;
    Ok(agent)
}

pub fn update(agent: &Agent) -> Result<(), String> {
    update_at(&dir(), agent)
}

pub fn update_at(dir: &Path, agent: &Agent) -> Result<(), String> {
    if get_at(dir, &agent.id).is_none() {
        return Err(format!(
            "no agent has the id {:?}. Create it first.",
            agent.id
        ));
    }
    let mut next = agent.clone();
    next.updated_at = now_secs();
    validate(&mut next)?;
    save_at(dir, &next)
}

pub fn forget(id: &str) -> Result<(), String> {
    forget_at(&dir(), id)
}

pub fn forget_at(dir: &Path, id: &str) -> Result<(), String> {
    if id == DEFAULT_ID {
        return Err("the default agent cannot be removed.".to_string());
    }
    let file = file_for(dir, id);
    if !file.exists() {
        return Err(format!("no agent has the id {id:?}."));
    }
    std::fs::remove_file(&file).map_err(|e| e.to_string())
}

fn validate(agent: &mut Agent) -> Result<(), String> {
    agent.name = agent.name.trim().to_string();
    agent.mascot = agent.mascot.trim().to_string();
    agent.soul = agent.soul.trim().to_string();
    if agent.name.len() > MAX_NAME_BYTES {
        return Err(format!(
            "the name is longer than {MAX_NAME_BYTES} bytes. Shorten it."
        ));
    }
    if agent.mascot.len() > MAX_MASCOT_BYTES {
        return Err(format!(
            "the mascot is longer than {MAX_MASCOT_BYTES} bytes. Shorten it."
        ));
    }
    if agent.soul.len() > MAX_SOUL_BYTES {
        return Err(format!(
            "the soul is longer than {MAX_SOUL_BYTES} bytes. Shorten it."
        ));
    }
    if let Some(rung) = &agent.rung {
        if crate::approval::ApprovalPolicy::parse(rung).is_none() {
            return Err(crate::approval::ApprovalPolicy::refusal(rung));
        }
    }
    Ok(())
}

fn save_at(dir: &Path, agent: &Agent) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(agent).map_err(|e| e.to_string())?;
    std::fs::write(file_for(dir, &agent.id), text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("whelk-agents-{}-{n}", std::process::id()))
    }

    #[test]
    fn an_empty_dir_seeds_a_default_agent() {
        let dir = temp();
        let agents = list_at(&dir);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].id, DEFAULT_ID);
        assert_eq!(agents[0].name, "Tuck");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_update_and_forget_round_trip() {
        let dir = temp();
        list_at(&dir);
        let made = create_at(&dir, "Morning Desk", "owl", "Watch the calendar.").unwrap();
        assert_eq!(made.id, "morning-desk");
        let mut next = get_at(&dir, "morning-desk").unwrap();
        next.soul = "Watch the calendar and the inbox.".to_string();
        update_at(&dir, &next).unwrap();
        assert_eq!(
            soul_for_at(&dir, Some("morning-desk")),
            "Watch the calendar and the inbox."
        );
        forget_at(&dir, "morning-desk").unwrap();
        assert!(get_at(&dir, "morning-desk").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_agent_cannot_be_forgotten() {
        let dir = temp();
        list_at(&dir);
        assert!(forget_at(&dir, DEFAULT_ID).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_duplicate_name_is_refused() {
        let dir = temp();
        list_at(&dir);
        create_at(&dir, "Scout", "crab", "").unwrap();
        assert!(create_at(&dir, "Scout", "crab", "").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_rung_is_refused() {
        let dir = temp();
        list_at(&dir);
        let mut agent = create_at(&dir, "Scout", "crab", "").unwrap();
        agent.rung = Some("sideways".to_string());
        assert!(update_at(&dir, &agent).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn soul_for_at(dir: &Path, id: Option<&str>) -> String {
        let agent = match id {
            Some(id) => get_at(dir, id),
            None => None,
        };
        agent
            .or_else(|| get_at(dir, DEFAULT_ID))
            .map(|a| a.soul)
            .unwrap_or_default()
    }
}
