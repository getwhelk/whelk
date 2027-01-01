pub const WELCOME_STEP: usize = 0;
pub const ANSWER_STEP: usize = 1;
pub const REVIEW_STEP: usize = 2;
pub const STEP_COUNT: usize = 3;

pub use whelk_record::store::KIND_WHELK_HUB;

pub use whelk_record::store::KIND_OPENAI_COMPAT;

pub use whelk_record::store::{KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENCODE};

pub const LOCAL_HUB_PORT: u16 = 41235;

pub fn is_cloud_server(server: &crate::store::Server) -> bool {
    server.kind == KIND_ANTHROPIC
        || (server.kind == KIND_OPENAI_COMPAT
            && whelk_core::exposure::endpoint_is_cloud(server.base_url.clone()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hub {
    OnDevice,
    ProviderDirect,
    CloudKey,
    ThisMachine,
    Discovered,
    Manual,
}

impl Hub {
    pub fn choices() -> [Hub; 3] {
        [Hub::ThisMachine, Hub::Discovered, Hub::Manual]
    }

    pub fn fallbacks() -> [Hub; 2] {
        [Hub::ProviderDirect, Hub::CloudKey]
    }

    pub fn default_choice() -> Hub {
        Hub::choices()[0]
    }

    pub fn needs_address(self) -> bool {
        matches!(self, Hub::Discovered | Hub::Manual | Hub::ProviderDirect)
    }

    pub fn server_kind(self) -> Option<&'static str> {
        match self {
            Hub::OnDevice => None,
            Hub::ProviderDirect => Some(KIND_OPENAI_COMPAT),
            Hub::CloudKey => Some(KIND_ANTHROPIC),
            Hub::ThisMachine | Hub::Discovered | Hub::Manual => Some(KIND_WHELK_HUB),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Hub::OnDevice => "The model on this device",
            Hub::ProviderDirect => "A model server or provider, reached directly",
            Hub::CloudKey => "A cloud model with your own key",
            Hub::ThisMachine => "A Whelk Server running on this machine",
            Hub::Discovered => "A Whelk Server on my network",
            Hub::Manual => "A Whelk Server at an address I will type",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Hub::OnDevice => "Answers offline. Short turns only, and you can add a server later.",
            Hub::ProviderDirect => {
                "LM Studio, Ollama, mlx-lm, vLLM or llama.cpp. Add a cloud key later, in settings."
            }
            Hub::CloudKey => {
                "Anthropic (Claude). Your prompts go to Anthropic, badged on each turn."
            }
            Hub::ThisMachine => "It has to be installed and running already.",
            Hub::Discovered => "One on your network, reached at an address you know.",
            Hub::Manual => "For a server reached over a VPN or by name.",
        }
    }
}

pub use whelk_core::approvals::SetupApprovals as Approvals;

pub const APPROVAL_POLICY_KEY: &str = "approvalPolicy";

pub fn approvals_is_recommended(choice: Approvals) -> bool {
    choice == whelk_core::approvals::setup_approvals_recommended()
}

pub fn stored_approvals(stored: Option<String>) -> Approvals {
    whelk_core::approvals::setup_approvals_from_stored(stored)
}

pub fn approvals_stored(choice: Approvals) -> String {
    whelk_core::approvals::setup_approvals_stored(choice)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenServer {
    pub base_url: String,
    pub kind: &'static str,
    pub name: String,
    pub dialect: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRow {
    pub term: String,
    pub detail: String,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupState {
    pub step: usize,
    pub hub: Option<Hub>,
    pub hub_address: String,
    pub hub_dialect: String,
    pub hub_token: String,
    pub agent_address: String,
    pub approvals: Option<Approvals>,
    pub default_model: String,
}

impl Default for SetupState {
    fn default() -> Self {
        SetupState {
            step: 0,
            hub: None,
            hub_address: String::new(),
            hub_dialect: String::new(),
            hub_token: String::new(),
            agent_address: String::new(),
            approvals: Some(whelk_core::approvals::setup_approvals_recommended()),
            default_model: "general".to_string(),
        }
    }
}

impl SetupState {
    pub fn is_first_step(&self) -> bool {
        self.step == 0
    }

    pub fn is_last_step(&self) -> bool {
        self.step == STEP_COUNT - 1
    }

    pub fn can_advance(&self) -> bool {
        match self.step {
            ANSWER_STEP => {
                self.hub.is_some()
                    && (self.hub != Some(Hub::CloudKey) || self.credential().is_some())
            }
            _ => true,
        }
    }

    pub fn applies(&self, _step: usize) -> bool {
        true
    }

    pub fn advance(&mut self) {
        self.step = (self.step + 1).min(REVIEW_STEP);
    }

    pub fn retreat(&mut self) {
        self.step = self.step.saturating_sub(1);
    }

    pub fn step_title(&self) -> &'static str {
        match self.step {
            WELCOME_STEP => "Your private AI",
            ANSWER_STEP => "Choose how Whelk answers",
            _ => "Start your first chat",
        }
    }

    fn hub_dialect_or_generic(&self) -> String {
        if self.hub_dialect.trim().is_empty() {
            "generic".to_string()
        } else {
            self.hub_dialect.clone()
        }
    }

    pub fn written_server(&self) -> Option<WrittenServer> {
        match self.hub? {
            Hub::OnDevice => None,
            Hub::ProviderDirect => {
                let base_url = normalized_base_url(&self.hub_address)?;
                Some(WrittenServer {
                    name: "A model server you run".to_string(),
                    base_url,
                    kind: KIND_OPENAI_COMPAT,
                    dialect: self.hub_dialect_or_generic(),
                    api_key: self.credential(),
                })
            }
            Hub::CloudKey => Some(WrittenServer {
                base_url: "https://api.anthropic.com".to_string(),
                name: "Anthropic (Claude, cloud)".to_string(),
                kind: KIND_ANTHROPIC,
                dialect: self.hub_dialect_or_generic(),
                api_key: self.credential(),
            }),
            Hub::ThisMachine => {
                let base_url = format!("http://127.0.0.1:{LOCAL_HUB_PORT}");
                Some(WrittenServer {
                    name: base_url.clone(),
                    base_url,
                    kind: KIND_WHELK_HUB,
                    dialect: self.hub_dialect_or_generic(),
                    api_key: self.credential(),
                })
            }
            Hub::Discovered | Hub::Manual => {
                let base_url = normalized_base_url(&self.hub_address)?;
                Some(WrittenServer {
                    name: base_url.clone(),
                    base_url,
                    kind: KIND_WHELK_HUB,
                    dialect: self.hub_dialect_or_generic(),
                    api_key: self.credential(),
                })
            }
        }
    }

    pub fn agent_server(&self) -> Option<WrittenServer> {
        let base_url = normalized_base_url(&self.agent_address)?;
        Some(WrittenServer {
            name: "An agent backend".to_string(),
            base_url,
            kind: KIND_OPENCODE,
            dialect: "generic".to_string(),
            api_key: None,
        })
    }

    pub fn written_servers(&self) -> Vec<WrittenServer> {
        match self.hub {
            Some(Hub::OnDevice) | None => Vec::new(),
            _ => self.written_server().into_iter().collect(),
        }
    }

    pub fn credential(&self) -> Option<String> {
        if !matches!(
            self.hub,
            Some(
                Hub::ThisMachine
                    | Hub::Discovered
                    | Hub::Manual
                    | Hub::CloudKey
                    | Hub::ProviderDirect
            )
        ) {
            return None;
        }
        let token = self.hub_token.trim();
        (!token.is_empty()).then(|| token.to_string())
    }

    pub fn writes_server_row(&self) -> bool {
        !self.written_servers().is_empty()
    }

    pub fn saves_hub_row(&self) -> bool {
        self.written_server()
            .is_some_and(|server| server.kind == KIND_WHELK_HUB)
    }

    pub fn summary(&self) -> Vec<SummaryRow> {
        vec![SummaryRow {
            term: "Answers".to_string(),
            detail: self.hub_summary(),
            applied: self.writes_server_row(),
        }]
    }

    fn hub_summary(&self) -> String {
        let typed = self.hub_address.trim();
        match self.hub {
            None => "Not chosen".to_string(),
            Some(Hub::OnDevice) => "The model on this device".to_string(),
            Some(Hub::ProviderDirect) => {
                if typed.is_empty() {
                    "A model server you run".to_string()
                } else {
                    typed.to_string()
                }
            }
            Some(Hub::CloudKey) => "Anthropic (Claude, cloud)".to_string(),
            Some(Hub::Manual) => {
                if typed.is_empty() {
                    "Not set".to_string()
                } else {
                    typed.to_string()
                }
            }
            Some(Hub::ThisMachine) => "Running here".to_string(),
            Some(Hub::Discovered) => {
                if typed.is_empty() {
                    "Found on your network".to_string()
                } else {
                    typed.to_string()
                }
            }
        }
    }
}

pub fn normalized_base_url(text: &str) -> Option<String> {
    crate::address::usable(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_is_never_refused_and_the_review_says_what_it_wrote() {
        let mut state = SetupState {
            step: REVIEW_STEP,
            ..SetupState::default()
        };
        assert!(!state.writes_server_row());
        assert!(
            state.can_advance(),
            "somebody with no server yet must still be able to leave first run"
        );
        assert!(
            !state.summary()[0].applied,
            "the review says no row was written, which is what stops it lying"
        );

        state.hub = Some(Hub::ThisMachine);
        assert!(state.writes_server_row());
        assert!(state.summary()[0].applied);

        let mut typed = SetupState {
            step: REVIEW_STEP,
            hub: Some(Hub::Discovered),
            ..SetupState::default()
        };
        assert!(
            !typed.writes_server_row(),
            "a chosen kind with no address writes nothing"
        );
        assert!(!typed.summary()[0].applied);
        typed.hub_address = "hub.local:41235".to_string();
        assert!(typed.writes_server_row());
        assert!(typed.summary()[0].applied);

        let here = SetupState {
            step: REVIEW_STEP,
            hub: Some(Hub::ThisMachine),
            ..SetupState::default()
        };
        let written = here.written_server().expect("a row");
        assert_eq!(
            written.base_url,
            format!("http://127.0.0.1:{LOCAL_HUB_PORT}")
        );
        assert_eq!(written.kind, KIND_WHELK_HUB);
        assert!(here.saves_hub_row());
    }

    #[test]
    fn the_flow_opens_with_nothing_chosen_and_the_answer_step_waits() {
        let fresh = SetupState::default();
        assert_eq!(fresh.hub, None, "no answer arrives pre-made");
        assert_eq!(
            fresh.approvals,
            Some(Approvals::ChangesAndCommands),
            "the recommended policy is set, so no step asks for it"
        );
        assert_eq!(fresh.step, WELCOME_STEP);
        assert!(fresh.can_advance(), "the welcome step asks nothing");
        assert!(fresh.written_server().is_none());

        assert!(
            !SetupState {
                step: ANSWER_STEP,
                ..SetupState::default()
            }
            .can_advance(),
            "the answer step cannot be walked past unanswered"
        );
        assert!(SetupState {
            step: ANSWER_STEP,
            hub: Some(Hub::ThisMachine),
            ..SetupState::default()
        }
        .can_advance());

        assert!(
            !SetupState {
                step: ANSWER_STEP,
                hub: Some(Hub::CloudKey),
                ..SetupState::default()
            }
            .can_advance(),
            "a cloud row with no key answers nothing"
        );
        assert!(SetupState {
            step: ANSWER_STEP,
            hub: Some(Hub::CloudKey),
            hub_token: "sk-ant-test".to_string(),
            ..SetupState::default()
        }
        .can_advance());
    }

    #[test]
    fn a_whitespace_cloud_key_does_not_advance_and_carries_no_key() {
        let mut state = SetupState {
            step: ANSWER_STEP,
            hub: Some(Hub::CloudKey),
            ..Default::default()
        };
        for blank in ["", "   ", "\t", "\n ", " \t\n"] {
            state.hub_token = blank.to_string();
            assert!(
                !state.can_advance(),
                "{blank:?}: a blank cloud key must not advance"
            );
            assert_eq!(state.credential(), None, "{blank:?}: blank is not a key");
            assert_eq!(
                state.written_server().and_then(|server| server.api_key),
                None,
                "{blank:?}: the cloud row would carry no key"
            );
        }
        state.hub_token = "sk-ant-test".to_string();
        assert!(state.can_advance());
        assert_eq!(state.credential(), Some("sk-ant-test".to_string()));
    }

    #[test]
    fn the_defaults_match_the_other_clients() {
        let state = SetupState::default();
        assert_eq!(state.step, 0);
        assert_eq!(
            state.approvals,
            Some(whelk_core::approvals::setup_approvals_recommended()),
            "the Recommended policy, on every client"
        );
        assert_eq!(state.default_model, "general");
        assert_eq!(state.hub_token, "");
    }

    #[test]
    fn the_approvals_choice_is_saved_in_the_spelling_every_client_reads() {
        assert_eq!(APPROVAL_POLICY_KEY, "approvalPolicy");
        assert_eq!(
            approvals_stored(Approvals::ChangesAndCommands),
            "changesAndCommands"
        );
        for choice in Approvals::ALL {
            assert_eq!(stored_approvals(Some(approvals_stored(choice))), choice);
        }
        assert_eq!(
            Approvals::ALL
                .into_iter()
                .filter(|choice| approvals_is_recommended(*choice))
                .collect::<Vec<_>>(),
            vec![Approvals::ChangesAndCommands],
            "exactly one choice is marked Recommended"
        );
    }

    #[test]
    fn the_whelk_server_choices_lead_and_the_other_ways_are_not_among_them() {
        assert_eq!(Hub::fallbacks(), [Hub::ProviderDirect, Hub::CloudKey]);
        assert!(!Hub::choices().contains(&Hub::OnDevice));
        assert!(!Hub::choices().contains(&Hub::ProviderDirect));
        assert!(!Hub::choices().contains(&Hub::CloudKey));
        for choice in Hub::choices() {
            assert_eq!(
                choice.server_kind(),
                Some(KIND_WHELK_HUB),
                "a lead choice is a Whelk Server"
            );
        }
        assert_ne!(Hub::default_choice(), Hub::OnDevice);
    }

    #[test]
    fn an_address_is_asked_for_where_there_is_one_to_type() {
        assert!(!Hub::OnDevice.needs_address());
        assert!(!Hub::ThisMachine.needs_address());
        assert!(!Hub::CloudKey.needs_address());
        assert!(Hub::Discovered.needs_address());
        assert!(Hub::Manual.needs_address());
        assert!(
            Hub::ProviderDirect.needs_address(),
            "the direct runtime is reached at one typed address in first run"
        );
    }

    #[test]
    fn an_address_that_is_not_one_writes_no_row() {
        let mut state = SetupState {
            hub: Some(Hub::Manual),
            ..Default::default()
        };
        for text in ["", "   ", "my hub", "http://", "http:// "] {
            state.hub_address = text.to_string();
            assert!(
                state.written_server().is_none(),
                "{text:?} was accepted as an address"
            );
            assert!(!state.writes_server_row(), "{text:?}");
        }
    }

    #[test]
    fn a_host_and_port_with_no_scheme_is_an_address() {
        let mut state = SetupState {
            hub: Some(Hub::Manual),
            hub_address: "localhost:1234".to_string(),
            ..Default::default()
        };
        assert_eq!(
            state.written_server().map(|s| s.base_url),
            Some("http://localhost:1234".to_string())
        );
        state.hub_address = "http://hub.local:41235/".to_string();
        assert_eq!(
            state.written_server().map(|s| s.base_url),
            Some("http://hub.local:41235".to_string())
        );
    }

    #[test]
    fn a_direct_runtime_writes_one_model_server_at_the_typed_address() {
        let mut state = SetupState {
            hub: Some(Hub::ProviderDirect),
            ..Default::default()
        };
        assert!(
            state.written_servers().is_empty(),
            "nothing until an address"
        );
        assert!(!state.writes_server_row());

        state.hub_address = "http://desk.local:1234".to_string();
        state.hub_token = "  sk-abc  ".to_string();
        let servers = state.written_servers();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].kind, KIND_OPENAI_COMPAT);
        assert_eq!(servers[0].base_url, "http://desk.local:1234");
        assert_eq!(servers[0].api_key, Some("sk-abc".to_string()));
        assert!(
            !state.saves_hub_row(),
            "a model server is not a Whelk Server"
        );
    }

    #[test]
    fn a_cloud_key_writes_an_anthropic_row() {
        let state = SetupState {
            hub: Some(Hub::CloudKey),
            hub_token: "sk-ant-test".to_string(),
            ..Default::default()
        };
        let written = state.written_server().expect("a row");
        assert_eq!(written.base_url, "https://api.anthropic.com");
        assert_eq!(written.kind, KIND_ANTHROPIC);
        assert_eq!(written.api_key, Some("sk-ant-test".to_string()));
        assert!(!state.saves_hub_row(), "a cloud key is not a Whelk Server");
    }

    #[test]
    fn the_credential_follows_the_choice() {
        let mut state = SetupState {
            hub: Some(Hub::ProviderDirect),
            hub_token: "  sk-abc  ".to_string(),
            ..Default::default()
        };
        assert_eq!(
            state.credential(),
            Some("sk-abc".to_string()),
            "the direct runtime's optional key rides with the row, trimmed"
        );

        state.hub = Some(Hub::Manual);
        assert_eq!(state.credential(), Some("sk-abc".to_string()));

        state.hub = Some(Hub::CloudKey);
        assert_eq!(state.credential(), Some("sk-abc".to_string()));

        state.hub_token = "   ".to_string();
        assert_eq!(state.credential(), None, "whitespace is not a token");
    }

    #[test]
    fn the_review_reads_back_the_single_answer() {
        let state = SetupState {
            hub: Some(Hub::ThisMachine),
            ..SetupState::default()
        };
        let summary = state.summary();
        assert_eq!(summary.len(), 1, "the review is the one answer, not a list");
        assert_eq!(summary[0].term, "Answers");
        assert!(summary[0].applied, "a chosen server writes a row");

        let fresh = SetupState::default();
        assert!(!fresh.summary()[0].applied);
        assert_eq!(fresh.summary()[0].detail, "Not chosen");
    }

    #[test]
    fn the_review_reads_back_the_direct_runtime() {
        let mut state = SetupState {
            hub: Some(Hub::ProviderDirect),
            ..Default::default()
        };
        assert_eq!(state.summary()[0].detail, "A model server you run");
        assert!(!state.summary()[0].applied);

        state.hub_address = "desk.local:1234".to_string();
        assert_eq!(state.summary()[0].detail, "desk.local:1234");
        assert!(state.summary()[0].applied);
    }

    #[test]
    fn stepping_cannot_leave_the_flow() {
        assert_eq!(STEP_COUNT, 3);
        let mut state = SetupState::default();
        assert!(state.is_first_step());
        state.retreat();
        assert_eq!(state.step, 0, "retreating from the first step stays");
        for _ in 0..STEP_COUNT * 2 {
            state.advance();
        }
        assert_eq!(state.step, REVIEW_STEP);
        assert!(state.is_last_step());
    }

    #[test]
    fn every_step_has_a_title() {
        let mut state = SetupState::default();
        for _ in 0..STEP_COUNT {
            assert!(!state.step_title().is_empty(), "step {}", state.step);
            state.advance();
        }
        assert_eq!(state.step_title(), "Start your first chat");
    }

    #[test]
    fn an_agent_address_writes_one_opencode_row_apart_from_the_hub() {
        let mut state = SetupState::default();
        assert!(state.agent_server().is_none(), "nothing until an address");

        for text in ["", "   ", "my agent", "http://"] {
            state.agent_address = text.to_string();
            assert!(state.agent_server().is_none(), "{text:?} is not an address");
        }

        state.agent_address = "mac-studio.local:4096".to_string();
        let agent = state.agent_server().expect("an opencode row");
        assert_eq!(agent.kind, KIND_OPENCODE);
        assert_eq!(agent.base_url, "http://mac-studio.local:4096");
        assert_eq!(agent.api_key, None);
        assert!(
            state.written_servers().is_empty(),
            "the agent is added in the moment, not through the review path"
        );
    }
}
