use serde_json::{json, Value};

use crate::{
    delete_reading_refusals, get, post_reading_refusals, probe_agent, sentence_for_end,
    HubStreamEnd,
};

pub const UPDATE_NOTE: &str =
    "Run whelk server update on the machine that runs Whelk Server. It restarts the server.";

pub const RESTART_NOTE: &str = "Restart Whelk Server to apply this change.";

const LOCKED_FIX: &str =
    "If the Mac that runs Whelk Server restarted, unlock it with FileVault, then check again.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub models_bytes: u64,
    pub free_bytes: u64,
    pub budget_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerHealth {
    pub version: String,
    pub channel: String,
    pub model_ready: bool,
    pub model: Option<String>,
    pub model_gap: Option<String>,
    pub disk: Option<Disk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Up(ServerHealth),
    Down { reachable: bool, sentence: String },
}

pub fn parse_app(body: &str) -> Option<ServerHealth> {
    let value: Value = serde_json::from_str(body).ok()?;
    value["protocol"].as_u64()?;
    let text = |key: &str| value[key].as_str().map(str::to_string);
    let disk = value["disk"].as_object().map(|disk| Disk {
        models_bytes: disk
            .get("models_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        free_bytes: disk.get("free_bytes").and_then(Value::as_u64).unwrap_or(0),
        budget_bytes: disk.get("budget_bytes").and_then(Value::as_u64),
    });
    Some(ServerHealth {
        version: text("version").unwrap_or_default(),
        channel: text("channel").unwrap_or_default(),
        model_ready: value["model_ready"].as_bool().unwrap_or(false),
        model: text("model"),
        model_gap: text("model_gap"),
        disk,
    })
}

pub fn down_sentence(end: &HubStreamEnd) -> String {
    let sentence = sentence_for_end(end);
    match end {
        HubStreamEnd::Unreachable { .. } => format!("{sentence} {LOCKED_FIX}"),
        _ => sentence,
    }
}

fn healthz_answers(base_url: &str) -> bool {
    get(&probe_agent(), base_url, None, "healthz").is_ok()
}

pub fn check(base_url: &str, token: Option<&str>) -> Health {
    match get(&probe_agent(), base_url, token, "app") {
        Ok(body) => match parse_app(&body) {
            Some(health) => Health::Up(health),
            None => Health::Down {
                reachable: true,
                sentence: down_sentence(&HubStreamEnd::ServerAnswerUnreadable),
            },
        },
        Err(end) => {
            let reachable =
                !matches!(end, HubStreamEnd::Unreachable { .. }) || healthz_answers(base_url);
            Health::Down {
                reachable,
                sentence: down_sentence(&end),
            }
        }
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn health_lines(health: &ServerHealth) -> Vec<String> {
    let model = match (&health.model, health.model_ready) {
        (Some(model), true) => format!("Model: {model} is ready."),
        (Some(model), false) => format!("Model: {model} is not ready."),
        (None, _) => "Model: none is loaded.".to_string(),
    };
    let mut lines = vec!["Server: reachable.".to_string(), model];
    if let Some(gap) = &health.model_gap {
        lines.push(gap.clone());
    }
    lines.push(format!("Version: {}", health.version));
    lines.push(format!("Channel: {}", health.channel));
    if let Some(disk) = &health.disk {
        lines.push(disk_line(disk));
    }
    lines
}

pub fn disk_line(disk: &Disk) -> String {
    let base = format!(
        "Disk: {} used by models, {} free",
        format_bytes(disk.models_bytes),
        format_bytes(disk.free_bytes)
    );
    match disk.budget_bytes {
        Some(budget) => format!("{base}, budget {}.", format_bytes(budget)),
        None => format!("{base}, no budget."),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledModel {
    pub repo: String,
    pub commit: String,
    pub bytes: u64,
    pub verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub repo: String,
    pub revision: String,
    pub state: PullState,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub error: Option<String>,
}

impl Pull {
    pub fn percent(&self) -> u8 {
        if self.bytes_total == 0 {
            return 0;
        }
        (self.bytes_done.min(self.bytes_total) * 100 / self.bytes_total) as u8
    }

    pub fn line(&self) -> String {
        match self.state {
            PullState::Running => format!(
                "{}: {} of {} ({}%).",
                self.repo,
                format_bytes(self.bytes_done),
                format_bytes(self.bytes_total),
                self.percent()
            ),
            PullState::Done => format!("{}: pulled and checked.", self.repo),
            PullState::Failed => format!(
                "{}: the pull failed. {}",
                self.repo,
                self.error.clone().unwrap_or_default()
            )
            .trim_end()
            .to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelManager {
    pub models: Vec<PulledModel>,
    pub pulls: Vec<Pull>,
    pub active: Option<String>,
}

pub fn parse_manager(body: &str) -> Option<ModelManager> {
    let value: Value = serde_json::from_str(body).ok()?;
    let models = value["models"]
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let files = entry["files"].as_array()?;
            Some(PulledModel {
                repo: entry["repo"].as_str()?.to_string(),
                commit: entry["commit"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(12)
                    .collect(),
                bytes: files.iter().filter_map(|f| f["size"].as_u64()).sum(),
                verified: !files.is_empty()
                    && files
                        .iter()
                        .all(|f| f["sha256"].as_str().is_some_and(|s| !s.is_empty())),
            })
        })
        .collect();
    let pulls = value["pulls"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    Some(Pull {
                        repo: entry["repo"].as_str()?.to_string(),
                        revision: entry["revision"].as_str().unwrap_or("main").to_string(),
                        state: match entry["state"].as_str()? {
                            "running" => PullState::Running,
                            "done" => PullState::Done,
                            _ => PullState::Failed,
                        },
                        bytes_done: entry["bytes_done"].as_u64().unwrap_or(0),
                        bytes_total: entry["bytes_total"].as_u64().unwrap_or(0),
                        error: entry["error"].as_str().map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let active = value["host"]["model"].as_str().map(str::to_string);
    Some(ModelManager {
        models,
        pulls,
        active,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatus {
    pub latest: String,
    pub available: bool,
    pub auto_update: bool,
}

impl UpdateStatus {
    pub fn line(&self) -> Option<String> {
        self.available
            .then(|| format!("An update is available: {}.", self.latest))
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(line) = self.line() {
            lines.push(line);
            lines.push(UPDATE_NOTE.to_string());
        }
        lines.push(self.timer_line());
        lines
    }

    pub fn timer_line(&self) -> String {
        if self.auto_update {
            "Automatic updates: on.".to_string()
        } else {
            "Automatic updates: off.".to_string()
        }
    }
}

pub fn parse_update(body: &str) -> Option<UpdateStatus> {
    let value: Value = serde_json::from_str(body).ok()?;
    Some(UpdateStatus {
        latest: value["latest"].as_str().unwrap_or_default().to_string(),
        available: value["available"].as_bool()?,
        auto_update: value["auto_update"].as_bool().unwrap_or(false),
    })
}

pub fn operator_update(base_url: &str, token: Option<&str>) -> Option<UpdateStatus> {
    let body = get(&probe_agent(), base_url, token, "admin/update").ok()?;
    parse_update(&body)
}

pub fn operator_models(base_url: &str, token: Option<&str>) -> Option<ModelManager> {
    let body = get(&probe_agent(), base_url, token, "admin/models").ok()?;
    parse_manager(&body)
}

pub fn pull_model(
    base_url: &str,
    token: Option<&str>,
    repo: &str,
    quant: Option<&str>,
) -> Result<(), HubStreamEnd> {
    let mut body = json!({ "repo": repo.trim() });
    if let Some(quant) = quant.map(str::trim).filter(|q| !q.is_empty()) {
        body["quant"] = json!(quant);
    }
    post_reading_refusals(base_url, token, "admin/models/pull", &body).map(|_| ())
}

pub fn delete_model(
    base_url: &str,
    token: Option<&str>,
    repo: &str,
) -> Result<ModelManager, HubStreamEnd> {
    let path = format!("admin/models/{}", repo.trim());
    let value = delete_reading_refusals(base_url, token, &path)?;
    parse_manager(&value.to_string()).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn switch_model(base_url: &str, token: Option<&str>, repo: &str) -> Result<(), HubStreamEnd> {
    write_setting(base_url, token, "WHELK_MODEL_HOST_MODEL", repo.trim())
}

pub fn budget_gb_setting(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }
    let gigabytes: f64 = trimmed.parse().ok()?;
    (gigabytes > 0.0 && gigabytes.is_finite()).then(|| trimmed.to_string())
}

pub fn set_disk_budget(
    base_url: &str,
    token: Option<&str>,
    gigabytes: &str,
) -> Result<(), HubStreamEnd> {
    let value = budget_gb_setting(gigabytes).ok_or_else(|| HubStreamEnd::Refused {
        said: "Write the budget as a number of gigabytes, like 200. Leave it empty for no budget."
            .to_string(),
    })?;
    write_setting(base_url, token, "WHELK_MODEL_DISK_BUDGET_GB", &value)
}

fn write_setting(
    base_url: &str,
    token: Option<&str>,
    name: &str,
    value: &str,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(base_url, token, "admin/settings", &json!({ name: value })).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeHub, OPERATOR_TOKEN};

    #[test]
    fn a_reachable_server_reports_model_version_channel_and_disk() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let Health::Up(health) = check(hub.base_url(), Some("member")) else {
            panic!("the fake is up");
        };
        assert!(health.model_ready);
        assert_eq!(health.model.as_deref(), Some("acme/coder-7b"));
        let lines = health_lines(&health);
        assert!(lines.contains(&"Model: acme/coder-7b is ready.".to_string()));
        assert!(lines.contains(&"Channel: live".to_string()));
        assert!(lines
            .contains(&"Disk: 4.5 GB used by models, 120.0 GB free, budget 200.0 GB.".to_string()));
    }

    #[test]
    fn a_down_server_gets_a_custody_sentence_and_no_transport_detail() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", closed.local_addr().expect("address"));
        drop(closed);
        let Health::Down {
            reachable,
            sentence,
        } = check(&base, Some("member"))
        else {
            panic!("nothing listens there");
        };
        assert!(!reachable);
        assert!(sentence.contains("FileVault"), "{sentence}");
        for raw in ["Connection refused", "os error", "tcp connect"] {
            assert!(!sentence.contains(raw), "{sentence}");
        }
    }

    #[test]
    fn a_refused_token_is_down_but_reachable() {
        let hub = FakeHub::start(|seen| match seen.route() {
            "/app" => crate::fake::Answer::Json(401, serde_json::json!({})),
            _ => crate::fake::Answer::ok(serde_json::json!({})),
        });
        let Health::Down { reachable, .. } = check(hub.base_url(), Some("wrong")) else {
            panic!("a 401 is down");
        };
        assert!(reachable);
    }

    #[test]
    fn only_the_operator_token_opens_the_model_manager() {
        let hub = FakeHub::whelk_server(&[], Vec::new());
        assert!(operator_models(hub.base_url(), Some("member")).is_none());
        let manager = operator_models(hub.base_url(), Some(OPERATOR_TOKEN)).expect("operator");
        assert_eq!(manager.active.as_deref(), Some("acme/coder-7b"));
        assert_eq!(manager.models.len(), 2);
        assert!(manager.models[0].verified);
        assert!(!manager.models[1].verified);
        assert_eq!(manager.pulls[0].percent(), 25);
        assert_eq!(
            manager.pulls[0].line(),
            "acme/big-70b: 2.0 GB of 8.0 GB (25%)."
        );
    }

    #[test]
    fn the_update_line_shows_only_when_an_update_is_available() {
        let hub = FakeHub::whelk_server(&[], Vec::new());
        assert!(operator_update(hub.base_url(), Some("member")).is_none());
        let status = operator_update(hub.base_url(), Some(OPERATOR_TOKEN)).expect("operator");
        assert_eq!(
            status.line().as_deref(),
            Some("An update is available: 2026.11.0.")
        );
        assert_eq!(status.timer_line(), "Automatic updates: off.");
        assert_eq!(status.lines().len(), 3);
        let current =
            parse_update(r#"{"latest":"2026.10.14","available":false,"auto_update":true}"#)
                .expect("parses");
        assert_eq!(current.line(), None);
        assert_eq!(current.lines(), ["Automatic updates: on."]);
        assert!(parse_update("{}").is_none());
    }

    #[test]
    fn pull_delete_switch_and_budget_write_through_the_admin_routes() {
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let token = Some(OPERATOR_TOKEN);
        pull_model(hub.base_url(), token, "acme/big-70b", Some("Q4_K_M")).expect("pull");
        delete_model(hub.base_url(), token, "acme/chat-3b").expect("delete");
        switch_model(hub.base_url(), token, "acme/chat-3b").expect("switch");
        set_disk_budget(hub.base_url(), token, "200").expect("budget");
        let seen = hub.seen();
        assert_eq!(seen[0].json()["quant"], "Q4_K_M");
        assert_eq!(seen[1].route(), "/admin/models/acme/chat-3b");
        assert_eq!(seen[2].json()["WHELK_MODEL_HOST_MODEL"], "acme/chat-3b");
        assert_eq!(seen[3].json()["WHELK_MODEL_DISK_BUDGET_GB"], "200");
        assert!(set_disk_budget(hub.base_url(), token, "lots").is_err());
    }

    #[test]
    fn a_member_token_cannot_write_a_setting() {
        let hub = FakeHub::whelk_server(&[], Vec::new());
        assert!(switch_model(hub.base_url(), Some("member"), "acme/x").is_err());
    }
}
