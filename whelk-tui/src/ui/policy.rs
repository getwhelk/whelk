use whelk_core::managed_policy::{ManagedPolicy, TrustedRoot};
use whelk_core::policy::TeamPolicy;
use whelk_record::store::KIND_WHELK_HUB;

use super::{now_ms, App};

pub(crate) type PolicyAnswers = std::sync::mpsc::Receiver<Vec<Option<String>>>;

fn now_seconds() -> i64 {
    now_ms() / 1000
}

impl App {
    pub(crate) fn team_policy(&self) -> TeamPolicy {
        self.record
            .store
            .effective_team_policy(now_seconds(), &self.policy_roots)
    }

    pub(crate) fn managed_policy(&self) -> Option<ManagedPolicy> {
        self.record
            .store
            .managed_policy(now_seconds(), &self.policy_roots)
    }

    pub(crate) fn servers_managed_by(&self) -> Option<String> {
        self.managed_policy()
            .filter(|managed| managed.policy.lock_servers)
            .map(|managed| managed.org)
    }

    pub(crate) fn loosest_rung(&self) -> usize {
        let policy = self.team_policy();
        whelk_server_client::APPROVAL_RUNGS
            .iter()
            .rposition(|rung| whelk_server_client::managed_policy::rung_allowed(&policy, rung))
            .unwrap_or_default()
    }

    pub(crate) fn refresh_managed_policy(&mut self) {
        let hubs: Vec<(String, Option<String>, Option<String>)> = self
            .record
            .store
            .servers()
            .unwrap_or_default()
            .into_iter()
            .filter(|server| server.kind == KIND_WHELK_HUB)
            .map(|server| {
                let (token, member) = crate::arm::credentials(&self.record.store, &server);
                (server.base_url, token, member)
            })
            .collect();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answers = hubs
                .iter()
                .map(|(base_url, token, member)| {
                    whelk_server_client::managed_policy::answer(
                        base_url,
                        token.as_deref(),
                        member.as_deref(),
                    )
                })
                .collect();
            let _ = sender.send(answers);
        });
        self.policy_fetch = Some(receiver);
    }

    pub(super) fn drain_policy_fetch(&mut self) -> bool {
        let answers = {
            let Some(receiver) = &self.policy_fetch else {
                return false;
            };
            match receiver.try_recv() {
                Ok(answers) => answers,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.policy_fetch = None;
                    return false;
                }
            }
        };
        self.policy_fetch = None;
        self.adopt_managed_answers(answers, now_seconds());
        true
    }

    pub(crate) fn adopt_managed_answers(&mut self, answers: Vec<Option<String>>, now: i64) {
        let roots: Vec<TrustedRoot> = self.policy_roots.clone();
        if let Err(error) = self.record.store.adopt_managed_policy(answers, now, &roots) {
            self.notice = Some((
                format!("Your organization's policy could not be saved on this device ({error}). Restart Whelk to try again."),
                true,
            ));
            return;
        }
        let policy = self.record.store.effective_team_policy(now, &roots);
        self.apply_retention(&policy, now.saturating_mul(1000));
    }

    pub(crate) fn apply_retention(&mut self, policy: &TeamPolicy, now_ms: i64) {
        let Ok(pruned) = self.record.store.prune_past_retention(policy, now_ms) else {
            return;
        };
        if pruned.is_empty() {
            return;
        }
        if let Ok(conversations) = self.record.conversations() {
            self.conversations = conversations;
        }
        self.selected = self
            .selected
            .min(self.conversations.len().saturating_sub(1));
        self.load_selected();
    }

    pub(crate) fn apply_retention_now(&mut self) {
        let policy = self.team_policy();
        self.apply_retention(&policy, now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{AddServer, ChatRoute, Overlay, Probed};
    use crossterm::event::KeyCode;
    use whelk_core::managed_policy::{
        managed_policy_after, verify_managed_policy, ManagedPolicyStatus,
    };
    use whelk_server_client::fake::{Answer, FakeHub};

    fn fixture() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        serde_json::from_str(&text).expect("the fixture is JSON")
    }

    fn roots(fixture: &serde_json::Value) -> Vec<TrustedRoot> {
        fixture["roots"]
            .as_array()
            .expect("roots")
            .iter()
            .map(|root| TrustedRoot {
                kid: root["kid"].as_str().unwrap().to_string(),
                public_key_hex: root["public_key_hex"].as_str().unwrap().to_string(),
            })
            .collect()
    }

    fn text(fixture: &serde_json::Value, name: &str) -> String {
        fixture[name].as_str().expect(name).to_string()
    }

    fn managed_app() -> App {
        let fixture = fixture();
        let mut app = crate::ui::tests::headless();
        app.policy_roots = roots(&fixture);
        app.adopt_managed_answers(vec![Some(text(&fixture, "signed"))], now_seconds());
        app
    }

    fn server(id: &str, kind: &str, name: &str) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: id.to_string(),
            name: name.to_string(),
            base_url: "http://127.0.0.1:1234".to_string(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("model".to_string()),
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 0,
        }
    }

    fn conversation(app: &mut App, id: &str, server_id: Option<&str>, updated_at: i64) {
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: id.to_string(),
                title: id.to_string(),
                created_at: updated_at,
                updated_at,
                pinned: false,
                server_id: server_id.map(str::to_string),
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        app.conversations = app.record.conversations().expect("readable");
        app.selected = app
            .conversations
            .iter()
            .position(|it| it.id == id)
            .unwrap_or_default();
    }

    #[test]
    fn the_shared_fixture_verifies_and_each_bad_form_is_refused() {
        let fixture = fixture();
        let roots = roots(&fixture);
        let now = fixture["now"].as_i64().unwrap();
        let ManagedPolicyStatus::Valid { managed } =
            verify_managed_policy(text(&fixture, "signed"), now, roots.clone())
        else {
            panic!("the signed fixture must verify");
        };
        assert_eq!(managed.org, fixture["org"].as_str().unwrap());
        let mut expected: TeamPolicy =
            serde_json::from_value(fixture["policy"].clone()).expect("a policy");
        expected.set_by = Some(managed.org.clone());
        assert_eq!(managed.policy, expected);
        for bad in [
            "tampered",
            "wrong_key",
            "expired",
            "another_org",
            "not_a_policy",
        ] {
            assert!(
                matches!(
                    verify_managed_policy(text(&fixture, bad), now, roots.clone()),
                    ManagedPolicyStatus::Invalid { .. }
                ),
                "{bad} must be refused"
            );
        }
        let signed = Some(text(&fixture, "signed"));
        for kept in ["tampered", "older"] {
            assert_eq!(
                managed_policy_after(
                    signed.clone(),
                    Some(text(&fixture, kept)),
                    now,
                    roots.clone()
                ),
                signed,
                "{kept} keeps the last good policy"
            );
        }
    }

    #[test]
    fn a_404_keeps_today_and_a_tampered_answer_keeps_the_last_good_policy() {
        let fixture = fixture();
        let none = FakeHub::start(|_| Answer::Json(404, serde_json::json!({})));
        let mut app = crate::ui::tests::headless();
        app.policy_roots = roots(&fixture);
        let answer = whelk_server_client::managed_policy::answer(none.base_url(), None, None);
        app.adopt_managed_answers(vec![answer], now_seconds());
        assert_eq!(app.managed_policy(), None);
        assert_eq!(app.team_policy(), TeamPolicy::default());

        let signed: serde_json::Value = serde_json::from_str(&text(&fixture, "signed")).unwrap();
        let managing = FakeHub::start(move |_| Answer::ok(signed.clone()));
        let answer = whelk_server_client::managed_policy::answer(managing.base_url(), None, None);
        app.adopt_managed_answers(vec![answer], now_seconds());
        assert_eq!(app.team_policy().set_by.as_deref(), Some("acme"));
        assert!(!app.team_policy().allow_cloud);

        app.adopt_managed_answers(vec![Some(text(&fixture, "tampered")), None], now_seconds());
        assert_eq!(
            app.record
                .store
                .setting(whelk_record::store::MANAGED_POLICY_KEY)
                .unwrap(),
            Some(text(&fixture, "signed"))
        );
        assert!(app.team_policy().lock_servers);
    }

    #[test]
    fn the_managed_lock_blocks_an_edit_and_names_the_org() {
        let mut app = managed_app();
        app.record
            .store
            .upsert_server(&server("s1", "openai_compat", "Studio"))
            .expect("row");
        app.toggle_servers();
        app.servers_key(KeyCode::Char('a'));
        app.servers_key(KeyCode::Enter);
        let Some(Overlay::Servers(panel)) = &app.overlay else {
            panic!("a locked list never opens the add or edit form");
        };
        assert!(panel.locked);
        assert_eq!(
            crate::ui::servers::locked_note(
                panel.locked_by.as_deref(),
                panel.managed_by.as_deref()
            ),
            "acme manages the server list, so it can't be changed here."
        );
    }

    #[test]
    fn the_cloud_switch_refuses_a_send_to_anthropic_and_allows_a_local_server() {
        let mut app = managed_app();
        app.record
            .store
            .upsert_server(&server("cloud", "anthropic", "Claude"))
            .expect("row");
        app.record
            .store
            .upsert_server(&server("local", "openai_compat", "Studio"))
            .expect("row");
        conversation(&mut app, "c-cloud", Some("cloud"), now_ms());
        assert!(matches!(
            app.chat_route(whelk_core::routing::RouterTask::General),
            ChatRoute::Unavailable
        ));
        assert_eq!(
            app.notice.as_ref().map(|(said, _)| said.as_str()),
            Some(
                "acme turned off cloud models, so this chat can't be sent to Claude. Pick a \
                 server on your own network."
            )
        );
        conversation(&mut app, "c-local", Some("local"), now_ms());
        assert!(matches!(
            app.chat_route(whelk_core::routing::RouterTask::General),
            ChatRoute::Ready(..)
        ));
    }

    #[test]
    fn the_cloud_switch_refuses_an_openai_compat_row_at_a_cloud_host() {
        let mut app = managed_app();
        app.record
            .store
            .upsert_server(&whelk_record::store::Server {
                base_url: "https://api.openai.com/v1".to_string(),
                ..server("hosted", "openai_compat", "OpenAI")
            })
            .expect("row");
        conversation(&mut app, "c-hosted", Some("hosted"), now_ms());
        assert!(matches!(
            app.chat_route(whelk_core::routing::RouterTask::General),
            ChatRoute::Unavailable
        ));
        assert_eq!(
            app.notice.as_ref().map(|(said, _)| said.as_str()),
            Some(
                "acme turned off cloud models, so this chat can't be sent to OpenAI. Pick a \
                 server on your own network."
            )
        );

        app.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            address: "https://api.openai.com/v1".to_string(),
            ..AddServer::default()
        })));
        app.write_server(Probed {
            kind: "openai_compat".to_string(),
            dialect: "generic".to_string(),
            models: Vec::new(),
        });
        assert_eq!(app.record.store.servers().unwrap().len(), 1);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert!(form.problem.is_some());
    }

    #[test]
    fn the_cloud_switch_refuses_to_add_a_cloud_row() {
        let mut app = managed_app();
        app.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            address: "127.0.0.1:1234".to_string(),
            ..AddServer::default()
        })));
        app.write_server(Probed {
            kind: "anthropic".to_string(),
            dialect: "generic".to_string(),
            models: Vec::new(),
        });
        assert!(app.record.store.servers().unwrap().is_empty());
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert_eq!(
            form.problem.as_deref(),
            Some("acme turned off cloud models, so cloud servers can't be used here.")
        );
    }

    #[test]
    fn the_allowlist_and_the_ceiling_bind_the_arm_plan() {
        let app = managed_app();
        let policy = app.team_policy();
        let plan = crate::arm::ArmPlan {
            conversation_id: "c1".to_string(),
            base_url: "http://hub".to_string(),
            kind: KIND_WHELK_HUB.to_string(),
            token: None,
            member: None,
            workspace: "/w".to_string(),
            model: "m".to_string(),
            system_prompt: None,
            preset_connector_ids: vec!["github".to_string(), "slack".to_string()],
            mcp_servers: Vec::new(),
            skills: Vec::new(),
            memory: true,
            policy: Some("network_only"),
            git: None,
        };
        let bound = crate::arm::bound_by(plan, &policy);
        assert_eq!(bound.policy, Some("writes"));
        assert_eq!(bound.preset_connector_ids, vec!["github".to_string()]);
        assert!(!bound.memory);
        assert_eq!(
            whelk_server_client::APPROVAL_RUNGS[app.loosest_rung()],
            "writes"
        );
    }

    #[test]
    fn retention_prunes_an_old_conversation_and_keeps_a_new_one() {
        let mut app = managed_app();
        let now = now_ms();
        conversation(&mut app, "old", None, now - 31 * 86_400_000);
        conversation(&mut app, "new", None, now - 86_400_000);
        app.apply_retention_now();
        let left: Vec<String> = app
            .record
            .store
            .conversations()
            .unwrap()
            .into_iter()
            .map(|it| it.id)
            .collect();
        assert_eq!(left, vec!["new".to_string()]);
    }
}
