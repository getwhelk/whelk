use crate::server_kind::{KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_WHELK_HUB};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Availability {
    Available,
    NotDownloaded,
    Unsupported,
    TooLongForThisTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RouterTask {
    General,
    Code,
    Research,
}

impl RouterTask {
    pub const ALL: [RouterTask; 3] = [RouterTask::General, RouterTask::Code, RouterTask::Research];

    pub fn wire(self) -> &'static str {
        match self {
            RouterTask::General => "general",
            RouterTask::Code => "code",
            RouterTask::Research => "research",
        }
    }

    pub fn from_wire(key: &str) -> Option<RouterTask> {
        RouterTask::ALL.into_iter().find(|task| task.wire() == key)
    }
}

pub const SERVER_ROUTE_PREFIX: &str = "whelk";

#[uniffi::export]
pub fn router_task_key(task: RouterTask) -> String {
    task.wire().to_string()
}

#[uniffi::export]
pub fn router_task_from_key(key: String) -> Option<RouterTask> {
    RouterTask::from_wire(&key)
}

#[uniffi::export]
pub fn router_tasks() -> Vec<RouterTask> {
    RouterTask::ALL.to_vec()
}

#[uniffi::export]
pub fn server_route_model(task: RouterTask) -> String {
    format!("{SERVER_ROUTE_PREFIX}/{}", task.wire())
}

pub fn server_route_task(model: &str) -> Option<RouterTask> {
    let (prefix, name) = model.split_once('/')?;
    if prefix != SERVER_ROUTE_PREFIX {
        return None;
    }
    RouterTask::from_wire(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RoutingPreference {
    Automatic,
    AlwaysOnDevice,
}

#[uniffi::export]
pub fn routing_preference_from_stored(value: Option<String>) -> RoutingPreference {
    match value.as_deref() {
        Some("always_on_device" | "ALWAYS_ON_DEVICE") => RoutingPreference::AlwaysOnDevice,
        _ => RoutingPreference::Automatic,
    }
}

#[uniffi::export]
pub fn routing_preference_stored(preference: RoutingPreference) -> String {
    match preference {
        RoutingPreference::Automatic => "automatic",
        RoutingPreference::AlwaysOnDevice => "always_on_device",
    }
    .to_string()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredRule {
    #[serde(rename = "taskType")]
    task_type: String,
    #[serde(rename = "serverID")]
    server_id: String,
    model: String,
}

#[uniffi::export]
pub fn decode_routing_rules(json: String) -> Vec<PinnedRule> {
    let stored: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|value| serde_json::from_value::<StoredRule>(value).ok())
        .filter_map(|rule| {
            RouterTask::from_wire(&rule.task_type).map(|task| PinnedRule {
                task,
                server_id: rule.server_id,
                model: rule.model,
            })
        })
        .collect()
}

#[uniffi::export]
pub fn encode_routing_rules(rules: Vec<PinnedRule>) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let stored: Vec<StoredRule> = rules
        .into_iter()
        .map(|rule| StoredRule {
            task_type: rule.task.wire().to_string(),
            server_id: rule.server_id,
            model: rule.model,
        })
        .collect();
    serde_json::to_string(&stored).unwrap_or_default()
}

#[uniffi::export]
pub fn set_routing_rule(rules: Vec<PinnedRule>, rule: PinnedRule) -> Vec<PinnedRule> {
    let mut next = clear_routing_rule(rules, rule.task);
    next.push(rule);
    next.sort_by_key(|rule| rule.task.wire());
    next
}

#[uniffi::export]
pub fn clear_routing_rule(rules: Vec<PinnedRule>, task: RouterTask) -> Vec<PinnedRule> {
    let mut next: Vec<PinnedRule> = rules.into_iter().filter(|rule| rule.task != task).collect();
    next.sort_by_key(|rule| rule.task.wire());
    next
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PinnedRule {
    pub task: RouterTask,
    pub server_id: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RoutingServer {
    pub id: String,
    pub on_device: bool,
    pub model_ids: Vec<String>,
    pub default_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RoutingCandidate {
    pub server_id: String,
    pub model: String,
    pub on_device: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RoutingRefusal {
    NoServer,
    OnDeviceUnsupported,
    OnDeviceNotDownloaded,
    OnDeviceTooLong,
}

#[uniffi::export]
pub fn routing_refusal_key(refusal: RoutingRefusal) -> String {
    refusal.wire().to_string()
}

impl RoutingRefusal {
    pub fn wire(self) -> &'static str {
        match self {
            RoutingRefusal::NoServer => "no_server",
            RoutingRefusal::OnDeviceUnsupported => "on_device_unavailable",
            RoutingRefusal::OnDeviceNotDownloaded => "on_device_not_downloaded",
            RoutingRefusal::OnDeviceTooLong => "on_device_too_long",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Placement {
    Run {
        candidate: RoutingCandidate,
        moved_because: Option<RoutingRefusal>,
    },
    Refuse {
        reason: RoutingRefusal,
    },
}

#[uniffi::export]
pub fn conversation_pins_route(server_id: Option<String>, model_id: Option<String>) -> bool {
    let named = |value: Option<String>| value.is_some_and(|id| !id.trim().is_empty());
    named(server_id) || named(model_id)
}

#[uniffi::export]
pub fn automatic_routing_applies(setting_is_automatic: bool, conversation_pinned: bool) -> bool {
    setting_is_automatic && !conversation_pinned
}

#[uniffi::export]
pub fn select_route(
    task: RouterTask,
    rules: Vec<PinnedRule>,
    servers: Vec<RoutingServer>,
    fallback_server_id: Option<String>,
    fallback_model: Option<String>,
) -> Option<RoutingCandidate> {
    let pinned = rules
        .iter()
        .find(|rule| rule.task == task)
        .and_then(|rule| {
            servers
                .iter()
                .find(|server| server.id == rule.server_id)
                .map(|server| (rule, server))
        });

    let (server_id, model) = match pinned {
        Some((rule, server)) => {
            let model = if still_offered(&rule.model, server) {
                Some(rule.model.clone())
            } else {
                server
                    .default_model
                    .clone()
                    .or_else(|| server.model_ids.first().cloned())
                    .or_else(|| fallback_model.clone())
            };
            (Some(server.id.clone()), model)
        }
        None => (fallback_server_id, fallback_model),
    };

    match (server_id, model) {
        (Some(server_id), Some(model)) => {
            let on_device = servers
                .iter()
                .find(|server| server.id == server_id)
                .map(|server| server.on_device)
                .unwrap_or(false);
            Some(RoutingCandidate {
                server_id,
                model,
                on_device,
            })
        }
        _ => None,
    }
}

fn still_offered(model: &str, server: &RoutingServer) -> bool {
    server.model_ids.is_empty() || server.model_ids.iter().any(|id| id == model)
}

#[uniffi::export]
pub fn select_chain(
    task: RouterTask,
    rules: Vec<PinnedRule>,
    servers: Vec<RoutingServer>,
) -> Vec<RoutingCandidate> {
    let mut chain: Vec<RoutingCandidate> = Vec::new();

    for rule in rules.iter().filter(|rule| rule.task == task) {
        let Some(server) = servers.iter().find(|server| server.id == rule.server_id) else {
            continue;
        };
        let model = if still_offered(&rule.model, server) {
            Some(rule.model.clone())
        } else {
            server
                .default_model
                .clone()
                .or_else(|| server.model_ids.first().cloned())
        };
        let Some(model) = model else {
            continue;
        };
        let candidate = RoutingCandidate {
            server_id: server.id.clone(),
            model,
            on_device: server.on_device,
        };
        if !chain.contains(&candidate) {
            chain.push(candidate);
        }
    }

    chain
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RoutingChoice {
    pub candidate: Option<RoutingCandidate>,
    pub fallback: Option<RoutingCandidate>,
}

#[uniffi::export]
pub fn prefer_on_device(
    selected: Option<RoutingCandidate>,
    on_device: Option<RoutingCandidate>,
    prefer: bool,
) -> RoutingChoice {
    match (prefer, on_device) {
        (true, Some(on_device)) => RoutingChoice {
            candidate: Some(on_device),
            fallback: selected,
        },
        _ => RoutingChoice {
            candidate: selected,
            fallback: None,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum RouteTier {
    WhelkServer,
    OperatorRuntime,
    OnDevice,
    Cloud,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RosterRow {
    pub id: String,
    pub kind: String,
}

#[uniffi::export]
pub fn route_tier(kind: String) -> Option<RouteTier> {
    match kind.as_str() {
        KIND_WHELK_HUB => Some(RouteTier::WhelkServer),
        KIND_OPENAI_COMPAT => Some(RouteTier::OperatorRuntime),
        KIND_ON_DEVICE => Some(RouteTier::OnDevice),
        KIND_ANTHROPIC => Some(RouteTier::Cloud),
        _ => None,
    }
}

#[uniffi::export]
pub fn automatic_server_order(rows: Vec<RosterRow>) -> Vec<String> {
    let mut ranked: Vec<(RouteTier, String)> = rows
        .into_iter()
        .filter_map(|row| route_tier(row.kind).map(|tier| (tier, row.id)))
        .collect();
    ranked.sort_by_key(|(tier, _)| *tier);
    ranked.into_iter().map(|(_, id)| id).collect()
}

#[uniffi::export]
pub fn automatic_server(rows: Vec<RosterRow>) -> Option<String> {
    automatic_server_order(rows).into_iter().next()
}

#[uniffi::export]
pub fn automatic_fallback_server(rows: Vec<RosterRow>, excluding: String) -> Option<String> {
    automatic_server_order(rows)
        .into_iter()
        .find(|id| *id != excluding)
}

#[uniffi::export]
pub fn place_turn(
    candidate: Option<RoutingCandidate>,
    availability: Availability,
    fallback: Option<RoutingCandidate>,
    stay_on_device: bool,
) -> Placement {
    let Some(candidate) = candidate else {
        return match fallback {
            Some(fallback) if !stay_on_device => Placement::Run {
                candidate: fallback,
                moved_because: Some(RoutingRefusal::NoServer),
            },
            _ => Placement::Refuse {
                reason: RoutingRefusal::NoServer,
            },
        };
    };

    if stay_on_device && !candidate.on_device {
        return Placement::Refuse {
            reason: RoutingRefusal::OnDeviceUnsupported,
        };
    }

    if availability == Availability::Available {
        return Placement::Run {
            candidate,
            moved_because: None,
        };
    }

    let reason = match availability {
        Availability::NotDownloaded => RoutingRefusal::OnDeviceNotDownloaded,
        Availability::TooLongForThisTurn => RoutingRefusal::OnDeviceTooLong,
        _ => RoutingRefusal::OnDeviceUnsupported,
    };

    if stay_on_device {
        return Placement::Refuse { reason };
    }

    match fallback {
        Some(fallback) => Placement::Run {
            candidate: fallback,
            moved_because: Some(reason),
        },
        None => Placement::Refuse { reason },
    }
}

#[uniffi::export]
pub fn place_preferred_turn(
    selected: Option<RoutingCandidate>,
    on_device: Option<RoutingCandidate>,
    on_device_availability: Availability,
    automatic_fallback: Option<RoutingCandidate>,
    stay_on_device: bool,
) -> Placement {
    let choice = prefer_on_device(selected, on_device, stay_on_device);
    let runs_on_device = choice
        .candidate
        .as_ref()
        .is_some_and(|candidate| candidate.on_device);
    let fallback = choice
        .fallback
        .or_else(|| automatic_fallback.filter(|_| runs_on_device));
    let availability = if runs_on_device {
        on_device_availability
    } else {
        Availability::Available
    };
    place_turn(choice.candidate, availability, fallback, stay_on_device)
}

#[uniffi::export]
pub fn fits_on_device(
    characters: u32,
    has_attachments: bool,
    accepts_images: bool,
    input_token_limit: Option<u32>,
) -> bool {
    if has_attachments && !accepts_images {
        return false;
    }
    match input_token_limit {
        None => true,
        Some(limit) => characters / CHARS_PER_TOKEN < limit,
    }
}

const CHARS_PER_TOKEN: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RosterServer {
    pub id: String,
    pub kind: String,
    pub model_ids: Vec<String>,
    pub default_model: Option<String>,
}

impl RosterServer {
    fn on_device(&self) -> bool {
        self.kind == KIND_ON_DEVICE
    }

    fn model_choice(&self) -> Option<String> {
        self.default_model
            .clone()
            .or_else(|| self.model_ids.first().cloned())
    }

    fn candidate(&self, model: String) -> RoutingCandidate {
        RoutingCandidate {
            server_id: self.id.clone(),
            model,
            on_device: self.on_device(),
        }
    }

    fn routing(&self) -> RoutingServer {
        RoutingServer {
            id: self.id.clone(),
            on_device: self.on_device(),
            model_ids: self.model_ids.clone(),
            default_model: self.default_model.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TurnRouting {
    pub preference: RoutingPreference,
    pub automatic: bool,
    pub task: RouterTask,
    pub rules: Vec<PinnedRule>,
    pub roster: Vec<RosterServer>,
    pub server_id: Option<String>,
    pub model: Option<String>,
    pub last_used_model: Option<String>,
    pub on_device_model: Option<String>,
    pub on_device_availability: Availability,
}

struct Roster<'a> {
    chat: Vec<&'a RosterServer>,
}

impl<'a> Roster<'a> {
    fn of(servers: &'a [RosterServer]) -> Self {
        Roster {
            chat: servers
                .iter()
                .filter(|server| route_tier(server.kind.clone()).is_some())
                .collect(),
        }
    }

    fn rows(&self) -> Vec<RosterRow> {
        self.chat
            .iter()
            .map(|server| RosterRow {
                id: server.id.clone(),
                kind: server.kind.clone(),
            })
            .collect()
    }

    fn find(&self, id: &str) -> Option<&'a RosterServer> {
        self.chat.iter().copied().find(|server| server.id == id)
    }

    fn automatic(&self) -> Option<&'a RosterServer> {
        automatic_server(self.rows()).and_then(|id| self.find(&id))
    }

    fn on_device(&self) -> Option<&'a RosterServer> {
        self.chat.iter().copied().find(|server| server.on_device())
    }

    fn fallback_from(&self, excluding: &str) -> Option<RoutingCandidate> {
        let row = automatic_fallback_server(self.rows(), excluding.to_string())
            .and_then(|id| self.find(&id))?;
        row.model_choice().map(|model| row.candidate(model))
    }
}

#[uniffi::export]
pub fn select_turn(routing: TurnRouting) -> Option<RoutingCandidate> {
    let roster = Roster::of(&routing.roster);
    let automatic_row = roster.automatic();
    let last_used_model = named(routing.last_used_model.clone());
    let fallback_model = |row: &RosterServer| {
        row.default_model
            .clone()
            .or_else(|| last_used_model.clone())
            .or_else(|| row.model_ids.first().cloned())
    };

    if routing.automatic {
        if let Some(server) = automatic_row.filter(|row| row.kind == KIND_WHELK_HUB) {
            return Some(server.candidate(server_route_model(routing.task)));
        }
        return select_route(
            routing.task,
            routing.rules,
            roster.chat.iter().map(|server| server.routing()).collect(),
            automatic_row.map(|row| row.id.clone()),
            automatic_row.and_then(fallback_model),
        );
    }

    let row = named(routing.server_id)
        .and_then(|id| roster.find(&id))
        .or(automatic_row)?;
    let model = named(routing.model).or_else(|| fallback_model(row))?;
    Some(row.candidate(model))
}

fn named(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[uniffi::export]
pub fn route_turn(routing: TurnRouting) -> Placement {
    let selected = select_turn(routing.clone());
    let roster = Roster::of(&routing.roster);
    let on_device_row = selected
        .as_ref()
        .and_then(|candidate| roster.find(&candidate.server_id))
        .filter(|row| row.on_device())
        .or_else(|| roster.on_device());
    let on_device = on_device_row.and_then(|row| {
        let model = match &selected {
            Some(candidate) if candidate.server_id == row.id => Some(candidate.model.clone()),
            _ => routing
                .on_device_model
                .clone()
                .or_else(|| row.model_choice()),
        };
        model.map(|model| row.candidate(model))
    });
    let fallback = on_device_row.and_then(|row| roster.fallback_from(&row.id));
    let availability = if on_device.is_some() {
        routing.on_device_availability
    } else {
        Availability::Unsupported
    };
    place_preferred_turn(
        selected,
        on_device,
        availability,
        fallback,
        routing.preference == RoutingPreference::AlwaysOnDevice,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difficulty {
    Routine,
    Hard,
}

impl Difficulty {
    pub fn wire(self) -> &'static str {
        match self {
            Difficulty::Routine => "routine",
            Difficulty::Hard => "hard",
        }
    }

    pub fn from_wire(key: &str) -> Option<Difficulty> {
        match key {
            "routine" => Some(Difficulty::Routine),
            "hard" => Some(Difficulty::Hard),
            _ => None,
        }
    }
}

pub fn difficulty_by_length(prompt_tokens: u32, routine_max_tokens: u32) -> Difficulty {
    if prompt_tokens <= routine_max_tokens {
        Difficulty::Routine
    } else {
        Difficulty::Hard
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderRung {
    pub difficulty: Difficulty,
    pub server_id: String,
    pub model: String,
}

pub fn select_rung(difficulty: Difficulty, ladder: Vec<LadderRung>) -> Option<LadderRung> {
    if let Some(exact) = ladder.iter().find(|rung| rung.difficulty == difficulty) {
        return Some(exact.clone());
    }
    let mut sorted = ladder;
    sorted.sort_by_key(|rung| rung.difficulty);
    sorted
        .iter()
        .rev()
        .find(|rung| rung.difficulty <= difficulty)
        .or_else(|| sorted.first())
        .cloned()
}

#[cfg(test)]
mod ladder_tests {
    use super::*;

    fn rung(difficulty: Difficulty, server_id: &str, model: &str) -> LadderRung {
        LadderRung {
            difficulty,
            server_id: server_id.to_string(),
            model: model.to_string(),
        }
    }

    #[test]
    fn a_short_turn_is_routine_and_a_long_turn_is_hard() {
        assert_eq!(difficulty_by_length(100, 4000), Difficulty::Routine);
        assert_eq!(difficulty_by_length(4000, 4000), Difficulty::Routine);
        assert_eq!(difficulty_by_length(4001, 4000), Difficulty::Hard);
    }

    #[test]
    fn a_difficulty_key_round_trips() {
        for difficulty in [Difficulty::Routine, Difficulty::Hard] {
            assert_eq!(Difficulty::from_wire(difficulty.wire()), Some(difficulty));
        }
        assert_eq!(Difficulty::from_wire("nonsense"), None);
    }

    #[test]
    fn an_empty_ladder_selects_nothing() {
        assert_eq!(select_rung(Difficulty::Routine, Vec::new()), None);
        assert_eq!(select_rung(Difficulty::Hard, Vec::new()), None);
    }

    #[test]
    fn each_band_takes_its_own_rung() {
        let ladder = vec![
            rung(Difficulty::Routine, "lmstudio", "qwen3"),
            rung(Difficulty::Hard, "anthropic", "claude"),
        ];
        assert_eq!(
            select_rung(Difficulty::Routine, ladder.clone()),
            Some(rung(Difficulty::Routine, "lmstudio", "qwen3"))
        );
        assert_eq!(
            select_rung(Difficulty::Hard, ladder),
            Some(rung(Difficulty::Hard, "anthropic", "claude"))
        );
    }

    #[test]
    fn a_hard_turn_with_only_a_routine_rung_stays_local() {
        let ladder = vec![rung(Difficulty::Routine, "lmstudio", "qwen3")];
        assert_eq!(
            select_rung(Difficulty::Hard, ladder),
            Some(rung(Difficulty::Routine, "lmstudio", "qwen3")),
            "with no hard rung a hard turn keeps the local model rather than leaving the network"
        );
    }

    #[test]
    fn a_routine_turn_with_only_a_hard_rung_uses_it() {
        let ladder = vec![rung(Difficulty::Hard, "anthropic", "claude")];
        assert_eq!(
            select_rung(Difficulty::Routine, ladder),
            Some(rung(Difficulty::Hard, "anthropic", "claude"))
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, models: &[&str], default: Option<&str>) -> RoutingServer {
        RoutingServer {
            id: id.to_string(),
            on_device: false,
            model_ids: models.iter().map(|m| m.to_string()).collect(),
            default_model: default.map(str::to_string),
        }
    }

    fn rule(task: RouterTask, server_id: &str, model: &str) -> PinnedRule {
        PinnedRule {
            task,
            server_id: server_id.to_string(),
            model: model.to_string(),
        }
    }

    fn candidate(server_id: &str, model: &str) -> RoutingCandidate {
        RoutingCandidate {
            server_id: server_id.to_string(),
            model: model.to_string(),
            on_device: false,
        }
    }

    fn on_device(server_id: &str, model: &str) -> RoutingCandidate {
        RoutingCandidate {
            on_device: true,
            ..candidate(server_id, model)
        }
    }

    #[test]
    fn a_pinned_conversation_takes_no_part_of_automatic_routing() {
        assert!(
            !automatic_routing_applies(true, true),
            "a chosen model decides the turn, so the classifier and the rules do not run"
        );
        assert!(automatic_routing_applies(true, false));
        assert!(!automatic_routing_applies(false, false));
        assert!(!automatic_routing_applies(false, true));
    }

    #[test]
    fn a_conversation_naming_neither_is_not_pinned() {
        assert!(!conversation_pins_route(None, None));
    }

    #[test]
    fn a_conversation_naming_a_model_alone_is_pinned() {
        assert!(
            conversation_pins_route(None, Some("lmstudio/gemma-3".into())),
            "choosing a model is the person answering where the turn goes"
        );
    }

    #[test]
    fn a_conversation_naming_a_server_alone_is_pinned() {
        assert!(conversation_pins_route(Some("srv-1".into()), None));
    }

    #[test]
    fn an_empty_name_is_not_a_choice() {
        assert!(!conversation_pins_route(
            Some("".into()),
            Some("   ".into())
        ));
    }

    #[test]
    fn a_pinned_rule_wins() {
        let selected = select_route(
            RouterTask::Code,
            vec![rule(RouterTask::Code, "s1", "big")],
            vec![server("s1", &["big", "small"], Some("small"))],
            Some("s2".into()),
            Some("other".into()),
        );
        assert_eq!(selected, Some(candidate("s1", "big")));
    }

    #[test]
    fn a_rule_for_another_task_does_not() {
        let selected = select_route(
            RouterTask::General,
            vec![rule(RouterTask::Code, "s1", "big")],
            vec![server("s1", &["big"], None)],
            Some("s2".into()),
            Some("other".into()),
        );
        assert_eq!(selected, Some(candidate("s2", "other")));
    }

    #[test]
    fn a_rule_for_a_deleted_server_falls_back() {
        let selected = select_route(
            RouterTask::Code,
            vec![rule(RouterTask::Code, "gone", "big")],
            vec![server("s1", &["big"], None)],
            Some("s1".into()),
            Some("big".into()),
        );
        assert_eq!(selected, Some(candidate("s1", "big")));
    }

    #[test]
    fn a_pinned_model_that_left_the_catalog_degrades_to_the_default() {
        let selected = select_route(
            RouterTask::Code,
            vec![rule(RouterTask::Code, "s1", "retired")],
            vec![server("s1", &["current"], Some("current"))],
            None,
            None,
        );
        assert_eq!(selected, Some(candidate("s1", "current")));
    }

    #[test]
    fn an_unfetched_catalog_is_not_evidence_against_a_pin() {
        let selected = select_route(
            RouterTask::Code,
            vec![rule(RouterTask::Code, "s1", "big")],
            vec![server("s1", &[], None)],
            None,
            None,
        );
        assert_eq!(selected, Some(candidate("s1", "big")));
    }

    #[test]
    fn nothing_pinned_and_nothing_to_fall_back_on_selects_nothing() {
        assert_eq!(
            select_route(RouterTask::General, vec![], vec![], None, None),
            None
        );
    }

    #[test]
    fn preferring_the_device_keeps_the_selected_row_as_the_fallback() {
        let choice = prefer_on_device(
            Some(candidate("mac", "big")),
            Some(on_device("device", "nano")),
            true,
        );
        assert_eq!(
            choice,
            RoutingChoice {
                candidate: Some(on_device("device", "nano")),
                fallback: Some(candidate("mac", "big")),
            }
        );
    }

    #[test]
    fn without_the_preference_the_device_is_not_consulted() {
        let choice = prefer_on_device(
            Some(candidate("mac", "big")),
            Some(on_device("device", "nano")),
            false,
        );
        assert_eq!(
            choice,
            RoutingChoice {
                candidate: Some(candidate("mac", "big")),
                fallback: None,
            }
        );
    }

    #[test]
    fn preferring_a_device_that_is_not_there_changes_nothing() {
        let choice = prefer_on_device(Some(candidate("mac", "big")), None, true);
        assert_eq!(choice.candidate, Some(candidate("mac", "big")));
        assert_eq!(choice.fallback, None);
    }

    #[test]
    fn an_available_candidate_runs() {
        let placement = place_turn(
            Some(candidate("s1", "big")),
            Availability::Available,
            None,
            false,
        );
        assert_eq!(
            placement,
            Placement::Run {
                candidate: candidate("s1", "big"),
                moved_because: None,
            }
        );
    }

    #[test]
    fn an_unavailable_candidate_falls_back_and_says_why() {
        let placement = place_turn(
            Some(on_device("device", "nano")),
            Availability::TooLongForThisTurn,
            Some(candidate("s1", "big")),
            false,
        );
        assert_eq!(
            placement,
            Placement::Run {
                candidate: candidate("s1", "big"),
                moved_because: Some(RoutingRefusal::OnDeviceTooLong),
            }
        );
    }

    #[test]
    fn each_reason_for_moving_survives_the_fallback() {
        for (availability, expected) in [
            (
                Availability::TooLongForThisTurn,
                RoutingRefusal::OnDeviceTooLong,
            ),
            (
                Availability::NotDownloaded,
                RoutingRefusal::OnDeviceNotDownloaded,
            ),
            (
                Availability::Unsupported,
                RoutingRefusal::OnDeviceUnsupported,
            ),
        ] {
            let named = format!("{availability:?}");
            let placement = place_turn(
                Some(on_device("device", "nano")),
                availability,
                Some(candidate("s1", "big")),
                false,
            );
            assert_eq!(
                placement,
                Placement::Run {
                    candidate: candidate("s1", "big"),
                    moved_because: Some(expected),
                },
                "wrong reason carried for {named}"
            );
        }
    }

    #[test]
    fn moving_and_refusing_give_the_same_reason() {
        for availability in [
            Availability::TooLongForThisTurn,
            Availability::NotDownloaded,
            Availability::Unsupported,
        ] {
            let named = format!("{availability:?}");
            let moved = place_turn(
                Some(on_device("device", "nano")),
                availability.clone(),
                Some(candidate("s1", "big")),
                false,
            );
            let refused = place_turn(Some(on_device("device", "nano")), availability, None, false);
            let Placement::Run { moved_because, .. } = moved else {
                panic!("expected a run with a fallback for {named}");
            };
            let Placement::Refuse { reason } = refused else {
                panic!("expected a refusal with no fallback for {named}");
            };
            assert_eq!(moved_because, Some(reason), "disagreed for {named}");
        }
    }

    #[test]
    fn staying_on_the_device_refuses_rather_than_falling_back() {
        let placement = place_turn(
            Some(on_device("device", "nano")),
            Availability::TooLongForThisTurn,
            Some(candidate("s1", "big")),
            true,
        );
        assert_eq!(
            placement,
            Placement::Refuse {
                reason: RoutingRefusal::OnDeviceTooLong,
            }
        );
    }

    #[test]
    fn each_way_of_being_unavailable_keeps_its_own_reason() {
        let refusal = |availability| match place_turn(
            Some(candidate("device", "nano")),
            availability,
            None,
            false,
        ) {
            Placement::Refuse { reason } => reason,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert_eq!(
            refusal(Availability::NotDownloaded),
            RoutingRefusal::OnDeviceNotDownloaded
        );
        assert_eq!(
            refusal(Availability::Unsupported),
            RoutingRefusal::OnDeviceUnsupported
        );
        assert_eq!(
            refusal(Availability::TooLongForThisTurn),
            RoutingRefusal::OnDeviceTooLong
        );
    }

    #[test]
    fn staying_on_the_device_refuses_a_row_that_is_not_the_device() {
        let placement = place_turn(
            Some(candidate("mac", "big")),
            Availability::Available,
            None,
            true,
        );
        assert_eq!(
            placement,
            Placement::Refuse {
                reason: RoutingRefusal::OnDeviceUnsupported,
            }
        );
    }

    #[test]
    fn nothing_selected_still_uses_a_fallback() {
        let placement = place_turn(
            None,
            Availability::Available,
            Some(candidate("s1", "big")),
            false,
        );
        assert_eq!(
            placement,
            Placement::Run {
                candidate: candidate("s1", "big"),
                moved_because: Some(RoutingRefusal::NoServer),
            }
        );
    }

    #[test]
    fn nothing_selected_and_nothing_to_fall_back_on_is_no_server() {
        assert_eq!(
            place_turn(None, Availability::Available, None, false),
            Placement::Refuse {
                reason: RoutingRefusal::NoServer,
            }
        );
    }

    #[test]
    fn a_turn_with_an_attachment_does_not_fit_a_model_that_refuses_images() {
        assert!(!fits_on_device(10, true, false, Some(4000)));
    }

    #[test]
    fn a_turn_with_an_image_fits_a_model_that_accepts_images() {
        assert!(fits_on_device(10, true, true, Some(4000)));
    }

    #[test]
    fn a_long_turn_does_not_fit_even_with_an_image() {
        assert!(!fits_on_device(12_000, true, true, Some(4000)));
    }

    #[test]
    fn a_long_turn_does_not_fit() {
        assert!(!fits_on_device(12_000, false, false, Some(4000)));
        assert!(fits_on_device(1_000, false, false, Some(4000)));
    }

    #[test]
    fn a_model_with_no_stated_limit_fits_anything() {
        assert!(fits_on_device(1_000_000, false, false, None));
    }

    #[test]
    fn the_refusal_spellings_are_the_ones_already_shipped() {
        assert_eq!(RoutingRefusal::NoServer.wire(), "no_server");
        assert_eq!(
            RoutingRefusal::OnDeviceUnsupported.wire(),
            "on_device_unavailable"
        );
        assert_eq!(
            RoutingRefusal::OnDeviceNotDownloaded.wire(),
            "on_device_not_downloaded"
        );
        assert_eq!(RoutingRefusal::OnDeviceTooLong.wire(), "on_device_too_long");
    }

    #[test]
    fn the_task_spellings_are_the_ones_already_persisted() {
        assert_eq!(RouterTask::General.wire(), "general");
        assert_eq!(RouterTask::Code.wire(), "code");
        assert_eq!(RouterTask::Research.wire(), "research");
    }
}

#[cfg(test)]
mod chain_tests {
    use super::*;

    fn server(id: &str, models: &[&str], default: Option<&str>) -> RoutingServer {
        RoutingServer {
            id: id.to_string(),
            on_device: false,
            model_ids: models.iter().map(|m| m.to_string()).collect(),
            default_model: default.map(str::to_string),
        }
    }

    fn rule(task: RouterTask, server: &str, model: &str) -> PinnedRule {
        PinnedRule {
            task,
            server_id: server.to_string(),
            model: model.to_string(),
        }
    }

    #[test]
    fn the_chain_is_the_task_s_rules_in_the_order_they_were_written() {
        let chain = select_chain(
            RouterTask::Code,
            vec![
                rule(RouterTask::Code, "a", "qwen3"),
                rule(RouterTask::General, "b", "gemma"),
                rule(RouterTask::Code, "b", "llama"),
            ],
            vec![server("a", &["qwen3"], None), server("b", &["llama"], None)],
        );

        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].server_id, "a");
        assert_eq!(chain[1].server_id, "b");
        assert_eq!(chain[1].model, "llama");
    }

    #[test]
    fn the_head_of_the_chain_is_what_select_route_picks() {
        let rules = vec![
            rule(RouterTask::General, "a", "qwen3"),
            rule(RouterTask::General, "b", "llama"),
        ];
        let servers = vec![server("a", &["qwen3"], None), server("b", &["llama"], None)];

        let chain = select_chain(RouterTask::General, rules.clone(), servers.clone());
        let single = select_route(RouterTask::General, rules, servers, None, None);

        assert_eq!(Some(chain[0].clone()), single);
    }

    #[test]
    fn a_rule_whose_server_is_gone_is_dropped_rather_than_ending_the_chain() {
        let chain = select_chain(
            RouterTask::General,
            vec![
                rule(RouterTask::General, "deleted", "qwen3"),
                rule(RouterTask::General, "alive", "llama"),
            ],
            vec![server("alive", &["llama"], None)],
        );

        assert_eq!(chain.len(), 1, "the surviving rule still routes");
        assert_eq!(chain[0].server_id, "alive");
    }

    #[test]
    fn a_pin_to_a_departed_model_degrades_to_the_server_default() {
        let chain = select_chain(
            RouterTask::General,
            vec![rule(RouterTask::General, "a", "gone")],
            vec![server("a", &["qwen3"], Some("qwen3"))],
        );

        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].model, "qwen3");
    }

    #[test]
    fn an_unfetched_catalog_trusts_the_pin() {
        let chain = select_chain(
            RouterTask::General,
            vec![rule(RouterTask::General, "a", "qwen3")],
            vec![server("a", &[], None)],
        );

        assert_eq!(chain[0].model, "qwen3");
    }

    #[test]
    fn a_repeated_server_and_model_appears_once() {
        let chain = select_chain(
            RouterTask::General,
            vec![
                rule(RouterTask::General, "a", "qwen3"),
                rule(RouterTask::General, "a", "qwen3"),
            ],
            vec![server("a", &["qwen3"], None)],
        );

        assert_eq!(chain.len(), 1);
    }

    #[test]
    fn a_task_with_no_rules_has_an_empty_chain() {
        let chain = select_chain(
            RouterTask::Research,
            vec![rule(RouterTask::General, "a", "qwen3")],
            vec![server("a", &["qwen3"], None)],
        );

        assert!(
            chain.is_empty(),
            "an empty chain is a refusal, not a default"
        );
    }

    #[test]
    fn a_server_with_nothing_to_offer_is_skipped() {
        let chain = select_chain(
            RouterTask::General,
            vec![
                rule(RouterTask::General, "empty", "gone"),
                rule(RouterTask::General, "b", "llama"),
            ],
            vec![
                RoutingServer {
                    id: "empty".into(),
                    on_device: false,
                    model_ids: vec!["something-else".into()],
                    default_model: None,
                },
                server("b", &["llama"], None),
            ],
        );

        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].model, "something-else");
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    fn row(id: &str, kind: &str) -> RosterRow {
        RosterRow {
            id: id.to_string(),
            kind: kind.to_string(),
        }
    }

    #[test]
    fn the_order_is_server_then_runtime_then_device_then_cloud() {
        let order = automatic_server_order(vec![
            row("claude", "anthropic"),
            row("phone", "on_device"),
            row("studio", "openai_compat"),
            row("server", "whelk_daemon"),
        ]);
        assert_eq!(order, vec!["server", "studio", "phone", "claude"]);
    }

    #[test]
    fn rows_in_one_tier_keep_the_order_they_were_added() {
        let order = automatic_server_order(vec![
            row("ollama", "openai_compat"),
            row("lmstudio", "openai_compat"),
        ]);
        assert_eq!(order, vec!["ollama", "lmstudio"]);
    }

    #[test]
    fn a_row_that_does_not_answer_chat_takes_no_part() {
        let order = automatic_server_order(vec![
            row("pi", "pi"),
            row("opencode", "opencode"),
            row("dsh", "acp_dsh"),
            row("later", "a_kind_from_a_newer_build"),
            row("phone", "on_device"),
        ]);
        assert_eq!(order, vec!["phone"]);
    }

    #[test]
    fn the_device_comes_before_the_cloud_and_after_any_runtime() {
        assert_eq!(
            automatic_server(vec![row("claude", "anthropic"), row("phone", "on_device")]),
            Some("phone".to_string())
        );
        assert_eq!(
            automatic_server(vec![
                row("phone", "on_device"),
                row("ollama", "openai_compat")
            ]),
            Some("ollama".to_string())
        );
    }

    #[test]
    fn the_cloud_is_chosen_only_when_nothing_else_is_there() {
        assert_eq!(
            automatic_server(vec![row("claude", "anthropic")]),
            Some("claude".to_string())
        );
        assert_eq!(automatic_server(vec![]), None);
    }

    #[test]
    fn the_fallback_is_the_next_best_row_that_is_not_the_one_that_failed() {
        let rows = vec![
            row("claude", "anthropic"),
            row("phone", "on_device"),
            row("ollama", "openai_compat"),
        ];
        assert_eq!(
            automatic_fallback_server(rows.clone(), "phone".into()),
            Some("ollama".to_string())
        );
        assert_eq!(
            automatic_fallback_server(rows, "ollama".into()),
            Some("phone".to_string())
        );
        assert_eq!(
            automatic_fallback_server(vec![row("phone", "on_device")], "phone".into()),
            None
        );
    }

    #[test]
    fn each_chat_kind_has_one_tier() {
        assert_eq!(
            route_tier("whelk_daemon".into()),
            Some(RouteTier::WhelkServer)
        );
        assert_eq!(
            route_tier("openai_compat".into()),
            Some(RouteTier::OperatorRuntime)
        );
        assert_eq!(route_tier("on_device".into()), Some(RouteTier::OnDevice));
        assert_eq!(route_tier("anthropic".into()), Some(RouteTier::Cloud));
        assert_eq!(route_tier("pi".into()), None);
    }

    #[test]
    fn a_pinned_conversation_still_ignores_the_order() {
        let server_first = automatic_server(vec![
            row("phone", "on_device"),
            row("server", "whelk_daemon"),
        ]);
        assert_eq!(server_first, Some("server".to_string()));
        assert!(!automatic_routing_applies(
            true,
            conversation_pins_route(Some("phone".into()), None)
        ));
    }
}

#[cfg(test)]
mod stored_tests {
    use super::*;

    fn rule(task: RouterTask, server: &str, model: &str) -> PinnedRule {
        PinnedRule {
            task,
            server_id: server.to_string(),
            model: model.to_string(),
        }
    }

    #[test]
    fn the_rule_json_is_the_spelling_both_apps_store() {
        let json = encode_routing_rules(vec![rule(RouterTask::Code, "lan", "coder")]);
        assert_eq!(
            json,
            r#"[{"taskType":"code","serverID":"lan","model":"coder"}]"#
        );
        assert_eq!(
            decode_routing_rules(json),
            vec![rule(RouterTask::Code, "lan", "coder")]
        );
    }

    #[test]
    fn no_rules_store_as_an_empty_string_and_read_back_as_none() {
        assert_eq!(encode_routing_rules(vec![]), "");
        assert!(decode_routing_rules(String::new()).is_empty());
        assert!(decode_routing_rules("not json".into()).is_empty());
    }

    #[test]
    fn a_rule_this_build_does_not_know_is_left_out_and_the_rest_survive() {
        let rules = decode_routing_rules(
            r#"[{"taskType":"translate","serverID":"a","model":"m"},{"serverID":"b"},{"taskType":"general","serverID":"c","model":"m"}]"#.into(),
        );
        assert_eq!(rules, vec![rule(RouterTask::General, "c", "m")]);
    }

    #[test]
    fn setting_a_task_replaces_its_rule_and_clearing_removes_it_in_task_order() {
        let rules = set_routing_rule(
            vec![
                rule(RouterTask::Research, "a", "r"),
                rule(RouterTask::Code, "a", "old"),
            ],
            rule(RouterTask::Code, "b", "new"),
        );
        assert_eq!(
            rules,
            vec![
                rule(RouterTask::Code, "b", "new"),
                rule(RouterTask::Research, "a", "r"),
            ]
        );
        assert_eq!(
            clear_routing_rule(rules, RouterTask::Code),
            vec![rule(RouterTask::Research, "a", "r")]
        );
    }

    #[test]
    fn the_preference_reads_every_spelling_a_build_wrote() {
        let read = |value: Option<&str>| routing_preference_from_stored(value.map(String::from));
        assert_eq!(
            read(Some("always_on_device")),
            RoutingPreference::AlwaysOnDevice
        );
        assert_eq!(
            read(Some("ALWAYS_ON_DEVICE")),
            RoutingPreference::AlwaysOnDevice
        );
        assert_eq!(read(Some("always_server")), RoutingPreference::Automatic);
        assert_eq!(read(None), RoutingPreference::Automatic);
        assert_eq!(
            routing_preference_stored(RoutingPreference::AlwaysOnDevice),
            "always_on_device"
        );
        assert_eq!(
            routing_preference_stored(RoutingPreference::Automatic),
            "automatic"
        );
    }

    #[test]
    fn a_server_route_names_the_task_under_the_whelk_prefix() {
        for task in RouterTask::ALL {
            assert_eq!(server_route_task(&server_route_model(task)), Some(task));
            assert_eq!(router_task_from_key(router_task_key(task)), Some(task));
        }
        assert_eq!(server_route_model(RouterTask::Code), "whelk/code");
        assert_eq!(server_route_task("lmstudio/code"), None);
        assert_eq!(server_route_task("whelk/nonsense"), None);
    }
}
