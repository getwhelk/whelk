use whelk_record::store::{Store, StoreError, KIND_ACP_DSH, KIND_WHELK_HUB};

#[derive(Debug, PartialEq, Eq)]
pub enum ArmError {
    NoHub,
    Record(String),
    Hub(String),
}

impl std::fmt::Display for ArmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArmError::NoHub => write!(
                f,
                "This device's record holds no Whelk Server, so there is no server for a workspace. \
                 Press Ctrl+N and give it your server's address and token: a Whelk Server is \
                 recognized on sight and saved as one."
            ),
            ArmError::Record(why) => write!(
                f,
                "The record could not be read ({why}), so the workspace was not added."
            ),
            ArmError::Hub(why) => write!(f, "{why}"),
        }
    }
}

impl From<StoreError> for ArmError {
    fn from(why: StoreError) -> Self {
        ArmError::Record(why.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Armed {
    pub session_id: String,
    pub base_url: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub workspace: String,
}

pub fn agent_servers(store: &Store) -> Result<Vec<whelk_record::store::Server>, StoreError> {
    Ok(store
        .servers()?
        .into_iter()
        .filter(|server| server.kind == KIND_WHELK_HUB || server.kind == KIND_ACP_DSH)
        .collect())
}

pub fn hub(store: &Store) -> Result<Option<whelk_record::store::Server>, StoreError> {
    Ok(agent_servers(store)?.into_iter().next())
}

#[derive(Clone)]
pub struct ArmPlan {
    pub conversation_id: String,
    pub base_url: String,
    pub kind: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub workspace: String,
    pub model: String,
    pub system_prompt: Option<String>,
    pub preset_connector_ids: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub skills: Vec<String>,
    pub memory: bool,
    pub policy: Option<&'static str>,
    pub git: Option<CloneSource>,
}

/// A repo for the server to clone at arm, in place of a workspace path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneSource {
    pub remote: String,
    pub base: String,
    pub branch: String,
}

/// Read a typed clone source. An empty remote means no clone. A plain
/// owner/repo becomes a GitHub HTTPS remote. base and branch default.
pub fn clone_source(remote: &str, base: &str, branch: &str) -> Option<CloneSource> {
    let raw = remote.trim();
    if raw.is_empty() {
        return None;
    }
    let remote = if raw.contains("://") || raw.contains('@') {
        raw.to_string()
    } else if raw.split('/').count() == 2 {
        format!("https://github.com/{raw}.git")
    } else {
        raw.to_string()
    };
    let base = base.trim();
    let branch = branch.trim();
    Some(CloneSource {
        remote,
        base: if base.is_empty() {
            "main".to_string()
        } else {
            base.to_string()
        },
        branch: if branch.is_empty() {
            "whelk/work".to_string()
        } else {
            branch.to_string()
        },
    })
}

pub fn credentials(
    store: &Store,
    server: &whelk_record::store::Server,
) -> (Option<String>, Option<String>) {
    let member = if server.has_api_key {
        whelk_record::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(store, &server.id, member.clone());
    (token, member)
}

fn stored(store: &Store, key: &str) -> Option<String> {
    store
        .setting(key)
        .ok()
        .flatten()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn seat_aware(store: &Store, server_id: &str, token: Option<String>) -> Option<String> {
    whelk_core::seat_report::bearer_for_server(
        server_id.to_string(),
        token,
        stored(store, crate::seat::SEAT_SERVER_KEY),
        stored(store, crate::seat::SEAT_LEASE_KEY),
    )
}

pub fn plan(store: &Store, conversation_id: &str) -> Result<ArmPlan, ArmError> {
    let Some(server) = hub(store)? else {
        return Err(ArmError::NoHub);
    };
    plan_on(store, conversation_id, server, None)
}

pub fn plan_on(
    store: &Store,
    conversation_id: &str,
    server: whelk_record::store::Server,
    model: Option<String>,
) -> Result<ArmPlan, ArmError> {
    let conversation = store
        .conversation_by_id(conversation_id)?
        .ok_or_else(|| ArmError::Record("that chat is not in the record".to_string()))?;

    let model = model
        .filter(|model| !model.trim().is_empty())
        .or_else(|| conversation.model_id.clone())
        .or_else(|| server.default_model.clone())
        .filter(|model| !model.trim().is_empty())
        .unwrap_or_else(|| {
            whelk_core::routing::server_route_model(whelk_core::routing::RouterTask::Code)
        });
    let workspace = server
        .workspace
        .clone()
        .map(|it| it.trim().to_string())
        .filter(|it| !it.is_empty())
        .unwrap_or_default();

    let system_prompt = store.system_prompt_for(conversation_id)?;

    let (token, member) = credentials(store, &server);

    Ok(ArmPlan {
        conversation_id: conversation_id.to_string(),
        base_url: server.base_url,
        kind: server.kind,
        token,
        member,
        workspace,
        model,
        system_prompt,
        preset_connector_ids: conversation.preset_connector_ids,
        mcp_servers: Vec::new(),
        skills: stored(store, &format!("skills.{conversation_id}"))
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default(),
        memory: stored(store, &format!("memory.{conversation_id}")).as_deref() == Some("1"),
        policy: None,
        git: None,
    })
}

pub fn bound_by(plan: ArmPlan, policy: &whelk_core::policy::TeamPolicy) -> ArmPlan {
    use whelk_server_client::managed_policy::{allowed_connectors, allows_connector, capped_rung};
    ArmPlan {
        policy: if plan.kind == KIND_WHELK_HUB {
            capped_rung(policy, plan.policy)
        } else {
            plan.policy
        },
        preset_connector_ids: allowed_connectors(policy, plan.preset_connector_ids),
        memory: plan.memory && allows_connector(policy, "memory"),
        ..plan
    }
}

pub fn mint(plan: &ArmPlan) -> Result<String, ArmError> {
    let git = plan.git.as_ref().map(|git| whelk_server_client::GitAsk {
        remote: &git.remote,
        base: &git.base,
        branch: &git.branch,
    });
    let session_id = whelk_server_client::create_session_naming(
        &plan.base_url,
        plan.token.as_deref(),
        plan.member.as_deref(),
        &whelk_server_client::SessionAsk {
            workspace: &plan.workspace,
            model: &plan.model,
            system_prompt: plan.system_prompt.as_deref(),
            mcp_servers: &plan.mcp_servers,
            skills: &plan.skills,
            policy: plan.policy,
            git,
            ..Default::default()
        },
        whelk_core::server_kind::session_path(&plan.kind),
    )
    .map_err(|end| {
        ArmError::Hub(
            end.said()
                .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end)),
        )
    })?;

    apply_preset_connectors(
        &plan.preset_connector_ids,
        &plan.base_url,
        plan.token.as_deref(),
        plan.member.as_deref(),
        &session_id,
    );
    if plan.memory {
        let _ = whelk_server_client::set_connector(
            &plan.base_url,
            plan.token.as_deref(),
            plan.member.as_deref(),
            &session_id,
            "memory",
            true,
        );
    }

    Ok(session_id)
}

pub fn finish(store: &mut Store, plan: &ArmPlan, session_id: &str) -> Result<Armed, ArmError> {
    let boundary = whelk_server_client::session::boundary(
        true,
        Some(plan.kind.clone()),
        Some(session_id.to_string()),
        Some(plan.base_url.clone()),
        (!plan.workspace.trim().is_empty()).then(|| plan.workspace.clone()),
    );
    append(store, &plan.conversation_id, &boundary)?;
    store.arm_conversation(
        &plan.conversation_id,
        session_id,
        &plan.kind,
        &plan.base_url,
        &plan.workspace,
    )?;

    Ok(Armed {
        session_id: session_id.to_string(),
        base_url: plan.base_url.clone(),
        token: plan.token.clone(),
        member: plan.member.clone(),
        workspace: plan.workspace.clone(),
    })
}

pub fn attach(
    store: &mut Store,
    summary: &whelk_server_client::HubSessionSummary,
) -> Result<(String, Armed, i64), ArmError> {
    attach_to(
        store,
        &summary.session_id,
        &summary.workspace,
        &summary.model,
    )
}

pub fn attach_to(
    store: &mut Store,
    session_id: &str,
    workspace: &str,
    model: &str,
) -> Result<(String, Armed, i64), ArmError> {
    let Some(server) = hub(&*store)? else {
        return Err(ArmError::NoHub);
    };

    let member = if server.has_api_key {
        whelk_record::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(store, &server.id, member.clone());

    let model = model.trim();
    let (conversation_id, cursor) = store.attach_session(
        session_id,
        &server.base_url,
        &server.kind,
        workspace,
        (!model.is_empty()).then_some(model),
        Some(&server.id),
        now_ms(),
    )?;

    let workspace = workspace.to_string();
    Ok((
        conversation_id,
        Armed {
            session_id: session_id.to_string(),
            base_url: server.base_url,
            token,
            member,
            workspace,
        },
        cursor.unwrap_or(whelk_server_client::session::FRESH),
    ))
}

fn apply_preset_connectors(
    wanted: &[String],
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
) {
    if wanted.is_empty() {
        return;
    }
    let Ok(catalog) = whelk_server_client::connectors(base_url, token, member, session_id) else {
        return;
    };
    let turn_on = whelk_core::preset::preset_connectors_to_enable(
        wanted.to_vec(),
        catalog
            .connectors
            .iter()
            .map(|connector| whelk_core::preset::PresetConnectorCandidate {
                id: connector.id.clone(),
                badged: connector.badged,
                enabled: connector.enabled,
            })
            .collect(),
    );
    for id in turn_on {
        let _ = whelk_server_client::set_connector(base_url, token, member, session_id, &id, true);
    }
}

pub fn disarm(store: &mut Store, conversation_id: &str) -> Result<(), ArmError> {
    let boundary = whelk_server_client::session::boundary(false, None, None, None, None);
    append(store, conversation_id, &boundary)?;
    store.disarm_conversation(conversation_id)?;
    Ok(())
}

fn append(
    store: &mut Store,
    conversation_id: &str,
    event: &whelk_core::event::SessionEvent,
) -> Result<(), ArmError> {
    let payload = serde_json::to_string(event)
        .map_err(|why| ArmError::Record(format!("the divider would not encode ({why})")))?;
    store
        .append_batch(
            conversation_id,
            now_ms(),
            &[(event.type_tag().to_string(), payload)],
        )
        .map_err(ArmError::from)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-tui-arm-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn server(id: &str, kind: &str) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: id.to_string(),
            name: "A server".to_string(),
            base_url: "http://hub.local:41235".to_string(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: false,
            workspace: Some("/src/whelk".to_string()),
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        }
    }

    #[test]
    fn a_record_with_no_hub_row_says_so_rather_than_defaulting() {
        let store = store("no-hub");
        store
            .upsert_server(&server("s1", "openai_compat"))
            .expect("row");

        assert_eq!(hub(&store).expect("reads"), None);
    }

    #[test]
    fn the_hub_row_is_the_one_with_the_hub_kind() {
        let store = store("finds-hub");
        store
            .upsert_server(&server("s1", "openai_compat"))
            .expect("row");
        store
            .upsert_server(&server("s2", KIND_WHELK_HUB))
            .expect("row");

        assert_eq!(
            hub(&store).expect("reads").map(|it| it.id),
            Some("s2".to_string())
        );
    }

    #[test]
    fn a_dsh_harness_row_is_armable_and_its_plan_carries_the_dsh_kind() {
        let store = store("dsh-plan");
        store
            .upsert_server(&server("s1", KIND_ACP_DSH))
            .expect("row");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: Some("qwen3".to_string()),
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("row");

        assert_eq!(
            hub(&store).expect("reads").map(|it| it.id),
            Some("s1".to_string())
        );
        let plan = plan(&store, "c1").expect("plans");
        assert_eq!(plan.kind, KIND_ACP_DSH);
        assert_eq!(
            whelk_core::server_kind::session_path(&plan.kind),
            "session/dsh"
        );
    }

    #[test]
    fn arm_with_no_model_falls_back_to_the_logical_route() {
        let store = store("no-model");
        let mut row = server("s1", KIND_WHELK_HUB);
        row.default_model = None;
        store.upsert_server(&row).expect("row");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("row");

        let plan = plan(&store, "c1").expect("plans with no model");
        assert_eq!(plan.model, "whelk/code");
    }

    #[test]
    fn arming_a_record_with_no_hub_refuses_before_it_reaches_a_socket() {
        let store = store("refuses");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("row");

        assert!(matches!(plan(&store, "c1"), Err(ArmError::NoHub)));
    }

    #[test]
    fn a_clone_source_expands_owner_repo_and_defaults_the_branches() {
        let source = clone_source("owner/repo", "", "").expect("a remote makes a source");
        assert_eq!(source.remote, "https://github.com/owner/repo.git");
        assert_eq!(source.base, "main");
        assert_eq!(source.branch, "whelk/work");
        let ssh = clone_source("git@example.com:owner/repo.git", "trunk", "x").unwrap();
        assert_eq!(ssh.remote, "git@example.com:owner/repo.git");
        assert_eq!(ssh.base, "trunk");
        assert_eq!(ssh.branch, "x");
        assert!(
            clone_source("  ", "", "").is_none(),
            "no remote means no clone"
        );
    }

    #[test]
    fn arming_a_hub_with_no_workspace_plans_an_empty_workspace() {
        let store = store("no-workspace");
        let mut hub_row = server("s1", KIND_WHELK_HUB);
        hub_row.workspace = None;
        store.upsert_server(&hub_row).expect("row");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: Some("qwen3".to_string()),
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("row");

        let plan = plan(&store, "c1").expect("a thread arms without a workspace (ADR-0165)");
        assert_eq!(
            plan.workspace, "",
            "no workspace means an empty workspace, not a refusal"
        );
    }

    #[test]
    fn disarming_writes_the_matching_divider_and_clears_the_row() {
        let mut store = store("disarm");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("row");
        store
            .arm_conversation("c1", "ses_1", KIND_WHELK_HUB, "http://hub.local", "~")
            .expect("armed");

        disarm(&mut store, "c1").expect("disarms");

        assert!(
            store.armed_conversations().expect("reads").is_empty(),
            "the row is cleared, or a relaunch resumes a session nobody is driving"
        );
        let events = store.events("c1").expect("events");
        let last: whelk_core::event::SessionEvent =
            serde_json::from_str(&events.last().expect("an event").payload).expect("decodes");
        let whelk_core::event::SessionEvent::AgentBoundary(boundary) = last else {
            panic!("the last event is not a divider");
        };
        assert!(!boundary.armed);
    }

    fn summary(session_id: &str) -> whelk_server_client::HubSessionSummary {
        whelk_server_client::HubSessionSummary {
            session_id: session_id.to_string(),
            workspace: "/src/whelk".to_string(),
            model: "qwen3".to_string(),
            looping: false,
            loop_remaining: 0,
            loop_total: 0,
            scheduled: false,
            interval_secs: None,
            awaiting_you: true,
            turns: 4,
            status: "waiting_for_you".to_string(),
            parent_id: None,
            shared: false,
        }
    }

    #[test]
    fn attaching_to_a_discovered_session_arms_a_fresh_conversation() {
        let mut store = store("attach");
        store
            .upsert_server(&server("s1", KIND_WHELK_HUB))
            .expect("row");

        let (conversation_id, armed, since) =
            attach(&mut store, &summary("ses_9")).expect("attaches");

        assert_eq!(armed.session_id, "ses_9");
        assert_eq!(
            since,
            whelk_server_client::session::FRESH,
            "a fresh attach replays the session from the start"
        );
        let rows = store.armed_conversations().expect("reads");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].session_id, "ses_9");
        assert_eq!(rows[0].conversation_id, conversation_id);

        let events = store.events(&conversation_id).expect("events");
        let last: whelk_core::event::SessionEvent =
            serde_json::from_str(&events.last().expect("an event").payload).expect("decodes");
        let whelk_core::event::SessionEvent::AgentBoundary(boundary) = last else {
            panic!("the divider was not written");
        };
        assert!(boundary.armed);
        assert_eq!(boundary.session_id.as_deref(), Some("ses_9"));
    }

    #[test]
    fn attaching_twice_to_one_session_reuses_the_conversation() {
        let mut store = store("attach-dedupe");
        store
            .upsert_server(&server("s1", KIND_WHELK_HUB))
            .expect("row");

        let (first, _, _) = attach(&mut store, &summary("ses_9")).expect("attaches");
        let (second, _, _) = attach(&mut store, &summary("ses_9")).expect("attaches again");

        assert_eq!(
            first, second,
            "a second attach opens the same conversation rather than a duplicate"
        );
        assert_eq!(store.armed_conversations().expect("reads").len(), 1);
    }

    #[test]
    fn re_attaching_resumes_from_the_cursor_rather_than_replaying() {
        let mut store = store("attach-resume");
        store
            .upsert_server(&server("s1", KIND_WHELK_HUB))
            .expect("row");

        let (conversation_id, _, first_since) =
            attach(&mut store, &summary("ses_9")).expect("attaches");
        assert_eq!(first_since, whelk_server_client::session::FRESH);
        store
            .set_agent_cursor(&conversation_id, 42)
            .expect("cursor advances");

        let (again, _, resume_since) = attach(&mut store, &summary("ses_9")).expect("re-attaches");

        assert_eq!(again, conversation_id);
        assert_eq!(
            resume_since, 42,
            "a second attach resumes from the stored cursor, so the log is not replayed and doubled"
        );
    }

    #[test]
    fn attaching_with_no_hub_refuses() {
        let mut store = store("attach-no-hub");
        assert_eq!(
            attach(&mut store, &summary("ses_9")).map(|_| ()),
            Err(ArmError::NoHub)
        );
    }
}
