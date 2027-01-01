use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use whelk_core::event::{
    Channel, MessageDelta, MessageEnd, MessageId, MessageStart, Role, SessionError, SessionEvent,
    StopReason,
};
use whelk_core::projection::{Segment, TranscriptMessage, TranscriptState};
use whelk_core::session_mode::SessionMode;

use crate::chat::{run_turn, TurnAnswer, TurnUpdate};
use crate::store::{Conversation, Store};

mod follow_ups;
mod move_offer;
mod pane_body;
mod panes;
mod route_offer;
mod row_item;
mod rows;
pub(crate) use rows::render_watched;

pub(crate) type OpenConversation = Rc<dyn Fn(&str, bool)>;

fn stored_setting(app: &App, key: &str) -> Option<String> {
    app.setting(key)
        .ok()
        .flatten()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) fn seat_aware(app: &App, server_id: &str, token: Option<String>) -> Option<String> {
    whelk_core::seat_report::bearer_for_server(
        server_id.to_string(),
        token,
        stored_setting(app, crate::seat::SEAT_SERVER_KEY),
        stored_setting(app, crate::seat::SEAT_LEASE_KEY),
    )
}

pub use crate::composer::Composer;

pub struct App {
    pub(crate) store: RefCell<Store>,
    armed: RefCell<std::collections::HashMap<String, ArmedSession>>,
    database: std::path::PathBuf,
    key: String,
    pub(crate) quick_chat: RefCell<Option<gtk4::Window>>,
    pub(crate) transcripts: RefCell<Vec<gtk4::Box>>,
    pub(crate) seal_notice: RefCell<Option<(String, Option<String>)>>,
    pending: RefCell<std::collections::HashMap<String, Vec<whelk_record::attachment::Attachment>>>,
    pub(crate) selected: RefCell<Option<String>>,
    panes: RefCell<whelk_core::session_panes::SessionPanes>,
    pane_widgets: RefCell<Option<panes::PaneWidgets>>,
    focused_pane: std::cell::Cell<Option<whelk_core::session_panes::PaneSide>>,
    running: RefCell<std::collections::HashMap<String, RunningTurn>>,
    arming: RefCell<std::collections::HashSet<String>>,
    agent_running: RefCell<std::collections::HashSet<String>>,
    session_live: RefCell<std::collections::HashMap<String, SessionLive>>,
    session_poll_busy: std::cell::Cell<bool>,
    away: RefCell<Option<whelk_server_client::HubAway>>,
    /// What the server said beside each conversation's last answer: the
    /// upstream that took the turn and whether it left the network. The
    /// header's CLOUD badge is drawn from this, per turn (RD-912).
    answered: RefCell<std::collections::HashMap<String, TurnAnswer>>,
    cloud_badge: RefCell<Option<gtk4::Label>>,
    model_badge: RefCell<Option<gtk4::Button>>,
    live_folds: RefCell<Vec<rows::LiveFold>>,
    lists: RefCell<Vec<rows::TranscriptList>>,
    sidebar: RefCell<Option<gtk4::ListBox>>,
    parked: RefCell<std::collections::HashMap<String, String>>,
    follow_up_sends: RefCell<std::collections::HashSet<String>>,
    retry_at: RefCell<Option<(String, i64)>>,
    move_offer: RefCell<whelk_server_client::move_offer::MoveOffer>,
    open_conversation: RefCell<Option<OpenConversation>>,
    sync_realtime: RefCell<Option<crate::sync_realtime::SyncRealtime>>,
    sync_status: RefCell<Option<whelk_core::sync_status::SyncStatus>>,
    sync_badge: RefCell<Option<gtk4::Label>>,
    sync_screen_status: RefCell<Option<gtk4::Label>>,
    pub(crate) policy_roots: RefCell<Vec<whelk_core::managed_policy::TrustedRoot>>,
    policy_fetch_busy: std::cell::Cell<bool>,
}

/// The badge's tooltip: which upstream took the last turn, when the server
/// named it.
pub(crate) fn cloud_sentence(upstream: Option<&str>) -> String {
    match upstream {
        Some(name) => {
            format!("This chat's last turn left your network: the server answered it with {name}.")
        }
        None => "This chat's last turn left your network: the server answered it with a \
             cloud provider."
            .to_string(),
    }
}

pub(crate) fn automatic_server(servers: Vec<crate::store::Server>) -> Option<crate::store::Server> {
    let rows = servers
        .iter()
        .map(|server| whelk_core::RosterRow {
            id: server.id.clone(),
            kind: server.kind.clone(),
        })
        .collect();
    let id = whelk_core::automatic_server(rows)?;
    servers.into_iter().find(|server| server.id == id)
}

pub(crate) fn delete_body(synced: bool) -> String {
    let mut body = "This deletes the conversation and every message in it from this device. \
                    There is no undo."
        .to_string();
    if synced {
        body.push_str(
            " Sync is on, so your server and your other devices keep the copies they already hold.",
        );
    }
    body
}

pub(crate) fn cloud_badge_sentence(
    answer: Option<&TurnAnswer>,
    server: Option<&crate::store::Server>,
) -> Option<String> {
    if let Some(answer) = answer {
        return answer
            .cloud
            .then(|| cloud_sentence(answer.upstream.as_deref()));
    }
    let server = server.filter(|server| crate::setup::is_cloud_server(server))?;
    Some(format!(
        "This chat leaves your network: {} is a cloud provider.",
        server.name
    ))
}

#[derive(Clone)]
struct RunningTurn {
    decoder: std::sync::Arc<whelk_core::stream_decoder::ChatStreamDecoder>,
    stop: std::sync::Arc<AtomicBool>,
}

/// The live agent status the server reports for an armed conversation, so the
/// sidebar row reads Working or Waiting for you rather than only Armed. It
/// mirrors Apple's `activeAgentState` and Android's session summary map.
#[derive(Clone, Default, PartialEq)]
struct SessionLive {
    looping: bool,
    awaiting: bool,
}

impl App {
    /// The armed hub session for a conversation, when one is armed (WHK-608).
    pub(crate) fn armed_session(&self, conversation_id: &str) -> Option<ArmedSession> {
        self.armed.borrow().get(conversation_id).cloned()
    }

    pub fn new(store: Store, database: std::path::PathBuf, key: String) -> Rc<Self> {
        Rc::new(App {
            store: RefCell::new(store),
            armed: RefCell::new(std::collections::HashMap::new()),
            pending: RefCell::new(std::collections::HashMap::new()),
            selected: RefCell::new(None),
            panes: RefCell::new(whelk_core::session_panes::session_panes_new()),
            pane_widgets: RefCell::new(None),
            focused_pane: std::cell::Cell::new(None),
            quick_chat: RefCell::new(None),
            transcripts: RefCell::new(Vec::new()),
            seal_notice: RefCell::new(None),
            running: RefCell::new(std::collections::HashMap::new()),
            arming: RefCell::new(std::collections::HashSet::new()),
            agent_running: RefCell::new(std::collections::HashSet::new()),
            session_live: RefCell::new(std::collections::HashMap::new()),
            session_poll_busy: std::cell::Cell::new(false),
            away: RefCell::new(None),
            live_folds: RefCell::new(Vec::new()),
            lists: RefCell::new(Vec::new()),
            answered: RefCell::new(std::collections::HashMap::new()),
            cloud_badge: RefCell::new(None),
            model_badge: RefCell::new(None),
            sidebar: RefCell::new(None),
            parked: RefCell::new(std::collections::HashMap::new()),
            follow_up_sends: RefCell::new(std::collections::HashSet::new()),
            retry_at: RefCell::new(None),
            move_offer: RefCell::new(whelk_server_client::move_offer::MoveOffer::default()),
            open_conversation: RefCell::new(None),
            sync_realtime: RefCell::new(None),
            sync_status: RefCell::new(None),
            sync_badge: RefCell::new(None),
            sync_screen_status: RefCell::new(None),
            policy_roots: RefCell::new(whelk_core::managed_policy::managed_policy_roots()),
            policy_fetch_busy: std::cell::Cell::new(false),
            database,
            key,
        })
    }

    pub(crate) fn set_open_conversation(&self, open: OpenConversation) {
        *self.open_conversation.borrow_mut() = Some(open);
    }

    pub(crate) fn open_conversation(&self, id: &str, arm: bool) {
        let open = self.open_conversation.borrow().clone();
        if let Some(open) = open {
            open(id, arm);
        }
    }

    pub(crate) fn note_answer(&self, conversation_id: &str, answer: TurnAnswer) {
        self.answered
            .borrow_mut()
            .insert(conversation_id.to_string(), answer);
        self.refresh_cloud_badge();
    }

    pub(crate) fn refresh_cloud_badge(&self) {
        let Some(badge) = self.cloud_badge.borrow().clone() else {
            return;
        };
        let sentence = self.selected.borrow().clone().and_then(|id| {
            let answer = self.answered.borrow().get(&id).cloned();
            let server = self.server_for(&id).ok().flatten();
            cloud_badge_sentence(answer.as_ref(), server.as_ref())
        });
        badge.set_tooltip_text(sentence.as_deref());
        badge.set_visible(sentence.is_some());
    }

    pub(crate) fn refresh_model_badge(&self) {
        let Some(badge) = self.model_badge.borrow().clone() else {
            return;
        };
        let text = self.selected.borrow().clone().and_then(|id| {
            let conversation = self.store.borrow().conversation_by_id(&id).ok().flatten()?;
            let model = conversation.model_id.clone()?;
            match whelk_core::reasoning::effective_reasoning_effort(
                model.clone(),
                conversation.reasoning_effort.clone(),
            ) {
                Some(effort) => Some(format!(
                    "{model} · {}",
                    whelk_core::reasoning::reasoning_effort_openai(effort)
                )),
                None => Some(model),
            }
        });
        match text {
            Some(text) => {
                badge.set_label(&text);
                badge.set_visible(true);
            }
            None => badge.set_visible(false),
        }
    }

    pub(crate) fn refresh_sync_badge(&self) {
        let Some(badge) = self.sync_badge.borrow().clone() else {
            return;
        };
        match self.sync_status.borrow().as_ref() {
            Some(status) => {
                badge.set_text(&crate::sync_realtime::badge_label(status));
                badge.set_visible(true);
            }
            None => badge.set_visible(false),
        }
    }

    pub(crate) fn set_sync_screen_status(&self, label: Option<gtk4::Label>) {
        *self.sync_screen_status.borrow_mut() = label;
        self.refresh_sync_screen();
    }

    fn refresh_sync_screen(&self) {
        let Some(label) = self.sync_screen_status.borrow().clone() else {
            return;
        };
        match self.sync_status.borrow().as_ref() {
            Some(status) => {
                label.set_text(&crate::sync_realtime::status_sentences(status).join(" "));
                label.set_visible(true);
            }
            None => label.set_visible(false),
        }
    }

    pub(crate) fn start_sync_realtime(self: &Rc<Self>) {
        *self.sync_realtime.borrow_mut() = None;
        if !crate::sync_view::is_enabled(self) {
            *self.sync_status.borrow_mut() = None;
            self.refresh_sync_badge();
            self.refresh_sync_screen();
            return;
        }
        let Some(hub) = self.hubs().into_iter().next() else {
            return;
        };
        let Ok(Some(sync_key)) = crate::key::sync_key_bytes() else {
            return;
        };
        let Ok(bytes) = crate::key::device_key_bytes() else {
            return;
        };
        let Some(device) = whelk_core::seal::device_public_key(bytes) else {
            return;
        };
        let member = if hub.has_api_key {
            crate::key::server_key(&hub.id).ok().flatten()
        } else {
            None
        };
        let token = seat_aware(self, &hub.id, member.clone());
        let inputs = crate::sync_realtime::SyncInputs {
            path: self.database_path(),
            record_key: self.record_key(),
            base_url: hub.base_url.clone(),
            token,
            member,
            sync_key,
            device,
        };
        let app = self.clone();
        let on_update: Rc<dyn Fn(whelk_core::sync_status::SyncStatus)> = Rc::new(move |status| {
            *app.sync_status.borrow_mut() = Some(status);
            app.refresh_sync_badge();
            app.refresh_sync_screen();
        });
        *self.sync_realtime.borrow_mut() =
            Some(crate::sync_realtime::SyncRealtime::start(inputs, on_update));
    }

    pub fn turn_is_running(&self, conversation_id: &str) -> bool {
        self.running.borrow().contains_key(conversation_id)
    }

    pub fn agent_turn_is_running(&self, conversation_id: &str) -> bool {
        self.armed.borrow().contains_key(conversation_id)
            && self.agent_running.borrow().contains(conversation_id)
    }

    fn note_agent_turn(&self, conversation_id: &str, running: bool) -> bool {
        let mut set = self.agent_running.borrow_mut();
        if running {
            set.insert(conversation_id.to_string())
        } else {
            set.remove(conversation_id)
        }
    }

    fn start_turn(
        &self,
        conversation_id: &str,
        assistant_message_id: &str,
        model: &str,
    ) -> Option<RunningTurn> {
        let mut running = self.running.borrow_mut();
        if running.contains_key(conversation_id) {
            return None;
        }
        let turn = RunningTurn {
            decoder: std::sync::Arc::new(whelk_core::stream_decoder::ChatStreamDecoder::new(
                assistant_message_id.to_string(),
                model.to_string(),
            )),
            stop: std::sync::Arc::new(AtomicBool::new(false)),
        };
        running.insert(conversation_id.to_string(), turn.clone());
        Some(turn)
    }

    #[must_use]
    fn stop_turn(&self, conversation_id: &str) -> Vec<String> {
        let Some(turn) = self.running.borrow_mut().remove(conversation_id) else {
            return Vec::new();
        };
        turn.stop.store(true, Ordering::Relaxed);
        let mut events = turn.decoder.finish_input();
        events.extend(turn.decoder.finish("cancelled".to_string()));
        events
    }

    fn finish_turn(&self, conversation_id: &str) {
        self.running.borrow_mut().remove(conversation_id);
    }

    pub fn reader(&self) -> (std::path::PathBuf, String) {
        (self.database.clone(), self.key.clone())
    }

    // A chat server is kept for selection only when this device can use it: an
    // on-device model, or a server that holds a credential (a stored key, or a
    // seat lease for a hub). A tokenless hub left by a failed seat pairing is
    // dropped, so it is never selected and never a silent dead server. A
    // non-chat server is left for automatic_server to handle.
    fn chat_credential_ok(&self, server: &crate::store::Server) -> bool {
        if !whelk_core::server_kind::is_chat_backend(&server.kind) {
            return true;
        }
        if server.kind == crate::setup::KIND_ON_DEVICE {
            return true;
        }
        if server.kind == crate::setup::KIND_WHELK_HUB {
            let token = crate::key::server_key(&server.id).ok().flatten();
            return seat_aware(self, &server.id, token).is_some();
        }
        true
    }

    fn selectable_servers(&self) -> Vec<crate::store::Server> {
        let all = self.store.borrow().servers().unwrap_or_default();
        all.into_iter()
            .filter(|server| self.chat_credential_ok(server))
            .collect()
    }

    pub(crate) fn server(&self) -> Result<Option<crate::store::Server>, crate::store::StoreError> {
        Ok(automatic_server(self.selectable_servers()))
    }

    fn server_for(
        &self,
        conversation_id: &str,
    ) -> Result<Option<crate::store::Server>, crate::store::StoreError> {
        let named = self
            .store
            .borrow()
            .conversations()?
            .into_iter()
            .find(|row| row.id == conversation_id)
            .and_then(|row| row.server_id);
        if let Some(id) = named {
            if let Some(server) = self.store.borrow().server_by_id(&id)? {
                return Ok(Some(server));
            }
        }
        self.server()
    }

    fn conversation_settings(&self, conversation_id: &str) -> (Option<String>, Option<String>) {
        self.store
            .borrow()
            .conversations()
            .ok()
            .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
            .map(|row| (row.model_id, row.system_prompt))
            .unwrap_or((None, None))
    }

    pub fn start_from_preset(
        &self,
        preset: &crate::store::Preset,
    ) -> Result<String, crate::store::StoreError> {
        let now = crate::window::now_ms_public();
        let conversation = crate::store::Conversation {
            id: mint_id("conv"),
            title: preset.name.clone(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: preset.server_id.clone(),
            model_id: preset.model_id.clone(),
            system_prompt: (!preset.system_prompt.trim().is_empty())
                .then(|| preset.system_prompt.clone()),
            reasoning_effort: None,
            preset_connector_ids: preset.connector_ids.clone(),
        };
        self.store.borrow().create_conversation(&conversation)?;
        Ok(conversation.id)
    }

    pub fn save_preset(
        &self,
        preset: &crate::store::Preset,
    ) -> Result<(), crate::store::StoreError> {
        self.store.borrow().upsert_preset(preset)
    }

    pub fn team_policy(&self) -> whelk_core::policy::TeamPolicy {
        self.store
            .borrow()
            .effective_team_policy(now_ms() / 1000, &self.policy_roots.borrow())
    }

    pub fn managed_policy(&self) -> Option<whelk_core::managed_policy::ManagedPolicy> {
        self.store
            .borrow()
            .managed_policy(now_ms() / 1000, &self.policy_roots.borrow())
    }

    pub fn servers_managed_by(&self) -> Option<String> {
        self.managed_policy()
            .filter(|managed| managed.policy.lock_servers)
            .map(|managed| managed.org)
    }

    pub fn servers_locked_note(&self) -> String {
        let policy = self.team_policy();
        match self.servers_managed_by() {
            Some(org) => whelk_server_client::managed_policy::servers_locked(&org),
            None => crate::settings_view::roster_locked_note(policy.set_by.as_deref()),
        }
    }

    pub fn send_refusal(&self, server: &crate::store::Server) -> Option<String> {
        whelk_server_client::managed_policy::cloud_refusal(
            &self.team_policy(),
            &server.kind,
            &server.base_url,
            &server.name,
        )
    }

    pub fn kind_refusal(&self, kind: &str) -> Option<String> {
        let policy = self.team_policy();
        (!whelk_server_client::managed_policy::allows_kind(&policy, kind)).then(|| {
            whelk_server_client::managed_policy::cloud_off(
                &whelk_server_client::managed_policy::owner(&policy),
            )
        })
    }

    pub fn add_refusal(&self, kind: &str, base_url: &str) -> Option<String> {
        whelk_server_client::managed_policy::add_refusal(&self.team_policy(), kind, base_url)
    }

    pub fn adopt_managed_answers(
        &self,
        answers: Vec<Option<String>>,
        now: i64,
    ) -> Result<Vec<String>, crate::store::StoreError> {
        let roots = self.policy_roots.borrow().clone();
        self.store
            .borrow()
            .adopt_managed_policy(answers, now, &roots)?;
        self.apply_retention(now.saturating_mul(1000))
    }

    pub fn apply_retention(&self, now_ms: i64) -> Result<Vec<String>, crate::store::StoreError> {
        let policy = self.team_policy();
        self.store.borrow().prune_past_retention(&policy, now_ms)
    }

    pub fn save_team_policy(
        &self,
        policy: &whelk_core::policy::TeamPolicy,
    ) -> Result<(), crate::store::StoreError> {
        self.store.borrow().set_setting(
            whelk_record::store::TEAM_POLICY_KEY,
            &whelk_core::policy::encode_policy(policy.clone()),
        )
    }

    pub fn forget_preset(&self, id: &str) -> Result<(), crate::store::StoreError> {
        self.store.borrow().remove_preset(id)
    }

    pub fn import_preset(
        &self,
        text: &str,
        arrived_as: whelk_core::preset::PresetOrigin,
    ) -> Result<(), PresetImportFailure> {
        let decoded = whelk_core::preset::decode_preset(text.to_string());
        let Some(shared) = decoded.preset else {
            return Err(PresetImportFailure::Format(
                decoded
                    .problem
                    .unwrap_or(whelk_core::preset::PresetProblem::Malformed),
            ));
        };
        let now = now_ms();
        let preset = imported_preset(shared, arrived_as, &mint_id("preset"), now);
        self.save_preset(&preset)
            .map_err(PresetImportFailure::Store)
    }

    pub fn export_preset(
        &self,
        preset: &crate::store::Preset,
    ) -> Result<String, crate::store::StoreError> {
        let shared = whelk_core::preset::SharedPreset {
            version: whelk_core::preset::CURRENT_VERSION,
            name: preset.name.clone(),
            system_prompt: preset.system_prompt.clone(),
            model_id: preset.model_id.clone(),
            connector_ids: preset.connector_ids.clone(),
            author: preset.author.clone(),
            exported_at: preset.exported_at.unwrap_or_else(|| now_ms() / 1000),
            origin: preset.origin.clone(),
            fingerprint: preset.fingerprint.clone(),
            signed_by: preset.signed_by.clone(),
            signature: preset.signature.clone(),
        };
        let stamped = if preset.fingerprint.is_none() {
            whelk_core::preset::stamp_preset(shared, whelk_core::preset::PresetOrigin::HandMade)
        } else {
            shared
        };
        if preset.fingerprint.is_none() {
            let mut written = preset.clone();
            written.fingerprint = stamped.fingerprint.clone();
            written.exported_at = Some(stamped.exported_at);
            written.origin = stamped.origin.clone();
            self.save_preset(&written)?;
        }
        Ok(whelk_core::preset::encode_preset(stamped))
    }

    pub fn start_in_project(
        &self,
        project: &crate::store::Project,
    ) -> Result<String, crate::store::StoreError> {
        let now = crate::window::now_ms_public();
        let conversation = crate::store::Conversation {
            id: mint_id("conv"),
            title: project.name.clone(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        self.store
            .borrow_mut()
            .create_conversation_in_project(&conversation, &project.id)?;
        Ok(conversation.id)
    }

    pub fn forget_project(&self, id: &str) -> Result<(), crate::store::StoreError> {
        self.store.borrow_mut().remove_project(id)
    }

    pub fn project_files(
        &self,
        project_id: &str,
    ) -> Result<Vec<crate::store::ProjectFile>, crate::store::StoreError> {
        self.store.borrow().project_files(project_id)
    }

    pub fn pin_project_file(
        &self,
        file: &crate::store::ProjectFile,
    ) -> Result<(), crate::store::StoreError> {
        self.store.borrow().add_project_file(file)
    }

    pub fn unpin_project_file(&self, id: &str) -> Result<(), crate::store::StoreError> {
        self.store.borrow().remove_project_file(id)
    }

    pub fn save_project(
        &self,
        project: &crate::store::Project,
    ) -> Result<(), crate::store::StoreError> {
        self.store.borrow().upsert_project(project)
    }

    pub fn presets(&self) -> Result<Vec<crate::store::Preset>, crate::store::StoreError> {
        self.store.borrow().presets()
    }

    pub fn projects(&self) -> Result<Vec<crate::store::Project>, crate::store::StoreError> {
        self.store.borrow().projects()
    }

    pub fn usage(&self) -> Result<Option<crate::usage::Usage>, crate::store::StoreError> {
        crate::usage::summarize(&self.store.borrow())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, crate::store::StoreError> {
        self.store.borrow().setting(key)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), crate::store::StoreError> {
        self.store.borrow().set_setting(key, value)
    }

    pub fn artifacts(&self) -> Vec<whelk_core::artifact::ArtifactEntry> {
        whelk_record::archive::artifacts(&self.store.borrow(), "Conversation".to_string())
    }

    pub(crate) fn database_path(&self) -> std::path::PathBuf {
        self.database.clone()
    }

    pub(crate) fn record_key(&self) -> String {
        self.key.clone()
    }

    pub fn filter_directory(&self) -> std::path::PathBuf {
        let directory = whelk_record::data_directory().join("content-filters");
        let _ = std::fs::create_dir_all(&directory);
        directory
    }

    pub fn hubs(&self) -> Vec<crate::store::Server> {
        self.store
            .borrow()
            .servers()
            .unwrap_or_default()
            .into_iter()
            .filter(|server| server.kind == crate::setup::KIND_WHELK_HUB)
            .collect()
    }

    pub fn agent_servers(&self) -> Vec<crate::store::Server> {
        self.store
            .borrow()
            .servers()
            .unwrap_or_default()
            .into_iter()
            .filter(|server| {
                server.kind == crate::setup::KIND_WHELK_HUB
                    || server.kind == crate::setup::KIND_ACP_DSH
            })
            .collect()
    }

    pub fn all_servers(&self) -> Vec<crate::store::Server> {
        self.store.borrow().servers().unwrap_or_default()
    }

    pub fn chat_servers(&self) -> Vec<crate::store::Server> {
        self.store
            .borrow()
            .servers()
            .unwrap_or_default()
            .into_iter()
            .filter(|server| {
                server.kind != crate::setup::KIND_WHELK_HUB
                    && server.kind != crate::setup::KIND_ACP_DSH
            })
            .collect()
    }

    pub fn server_for_public(&self, conversation_id: &str) -> Option<crate::store::Server> {
        self.server_for(conversation_id).ok().flatten()
    }

    pub fn conversation_model(&self, conversation_id: &str) -> Option<String> {
        self.conversation_settings(conversation_id).0
    }

    pub fn save_server(
        &self,
        server: &crate::store::Server,
    ) -> Result<(), crate::store::StoreError> {
        self.store.borrow().upsert_server(server)
    }

    pub fn archive_bytes(&self) -> Result<Vec<u8>, crate::archive_view::ArchiveFailure> {
        crate::archive_view::plaintext(&self.store.borrow(), now_ms())
    }

    pub fn write_archive(
        &self,
        plaintext: &[u8],
    ) -> Result<crate::archive_view::ImportCount, crate::archive_view::ArchiveFailure> {
        crate::archive_view::write(&mut self.store.borrow_mut(), plaintext, &mint_id)
    }

    pub fn today_stamp(&self) -> String {
        gtk4::glib::DateTime::now_local()
            .ok()
            .and_then(|now| now.format("%Y%m%d").ok())
            .map(|text| text.to_string())
            .unwrap_or_else(|| "archive".to_string())
    }
}

pub fn shell(application: &adw::Application) -> adw::ApplicationWindow {
    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title("Whelk")
        .default_width(1000)
        .default_height(680)
        .build();

    let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    sidebar.add_css_class("whelk-sidebar");
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.add_css_class("whelk-content");
    let split = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    split.set_position(280);
    split.set_start_child(Some(&sidebar));
    split.set_end_child(Some(&content));
    split.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&split);
    window.set_content(Some(&layout));
    window
}

pub fn build(application: &adw::Application, window: &adw::ApplicationWindow, app: Rc<App>) {
    let window = window.clone();

    unsafe { window.set_data("whelk-app", app.clone()) };

    let split = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    split.set_position(280);

    let sidebar = gtk4::ListBox::new();
    *app.sidebar.borrow_mut() = Some(sidebar.clone());
    sidebar.add_css_class("whelk-sidebar");
    sidebar.set_selection_mode(gtk4::SelectionMode::Single);

    let sidebar_scroll = gtk4::ScrolledWindow::new();
    sidebar_scroll.set_child(Some(&sidebar));
    sidebar_scroll.set_vexpand(true);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search chats"));
    search.set_margin_top(8);
    search.set_margin_bottom(8);
    search.set_margin_start(8);
    search.set_margin_end(8);

    let sidebar_column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    sidebar_column.add_css_class("whelk-sidebar");
    sidebar_column.append(&search);
    sidebar_column.append(&sidebar_scroll);

    let primary = pane_body::build(&app, &window, whelk_core::session_panes::PaneSide::Primary);
    let (transcript, entry, send, chips) = (
        primary.transcript.clone(),
        primary.entry.clone(),
        primary.send.clone(),
        primary.chips.clone(),
    );

    split.set_start_child(Some(&sidebar_column));
    split.set_end_child(Some(&panes::install(&app, &window, primary)));

    let header = adw::HeaderBar::new();
    let sidebar_toggle = icon_button("sidebar-show-symbolic", "Hide the chats");
    header.pack_start(&sidebar_toggle);

    let new_chat = icon_button("list-add-symbolic", "New chat");
    header.pack_start(&new_chat);

    let servers = icon_button("network-server-symbolic", "Servers");
    header.pack_end(&servers);

    let arm = icon_button("folder-new-symbolic", "Add a workspace");
    arm.set_visible(!app.agent_servers().is_empty());
    header.pack_start(&arm);

    let cloud_badge = gtk4::Label::new(Some("CLOUD"));
    cloud_badge.add_css_class("whelk-seal");
    cloud_badge.set_visible(false);
    header.pack_start(&cloud_badge);
    *app.cloud_badge.borrow_mut() = Some(cloud_badge);

    let model_badge = gtk4::Button::new();
    model_badge.add_css_class("flat");
    model_badge.add_css_class("whelk-mono");
    model_badge.set_tooltip_text(Some("Choose the model and effort"));
    model_badge.set_visible(false);
    {
        let (app, window) = (app.clone(), window.clone());
        model_badge.connect_clicked(move |_| {
            if let Some(id) = app.selected.borrow().clone() {
                crate::model_effort_view::present(&app, &window, &id);
            }
        });
    }
    header.pack_start(&model_badge);
    *app.model_badge.borrow_mut() = Some(model_badge);

    let sync_badge = gtk4::Label::new(None);
    sync_badge.add_css_class("whelk-label");
    sync_badge.set_visible(false);
    header.pack_start(&sync_badge);
    *app.sync_badge.borrow_mut() = Some(sync_badge);
    app.start_sync_realtime();
    app.refresh_sync_badge();

    let diff = icon_button("view-dual-symbolic", "Changes");
    header.pack_start(&diff);

    let rewind = icon_button("edit-undo-symbolic", "Rewind to checkpoint");
    header.pack_start(&rewind);

    let artifacts = icon_button("view-paged-symbolic", "Artifacts");
    header.pack_end(&artifacts);

    let add_to_session = add_to_session_button(&app, &window, &transcript, &chips);
    header.pack_start(&add_to_session);

    let connectors = icon_button("network-transmit-receive-symbolic", "Connectors");
    header.pack_start(&connectors);

    let usage = icon_button("view-list-symbolic", "Usage");
    header.pack_end(&usage);

    let presets = icon_button("view-paged-symbolic", "Projects");
    header.pack_end(&presets);

    let sessions = icon_button("network-workgroup-symbolic", "Sessions on your server");
    header.pack_end(&sessions);

    let export = icon_button("document-save-symbolic", "Export this chat as Markdown");
    header.pack_end(&export);

    let settings = icon_button("preferences-system-symbolic", "Settings");
    header.pack_end(&settings);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&header);
    layout.append(&crate::sync_view::invite_banner(&app, &window));
    layout.append(&split);
    window.set_content(Some(&layout));

    install_row_actions(&app, &window, &sidebar, &transcript);
    install_app_menu(
        application,
        &window,
        &header,
        &app,
        &sidebar,
        &transcript,
        &new_chat,
        &servers,
        &presets,
        &usage,
        &export,
        &settings,
    );

    {
        let (app, window, transcript) = (app.clone(), window.clone(), transcript.clone());
        export.connect_clicked(move |_| {
            let Some(id) = app.selected.borrow().clone() else {
                return;
            };
            export_conversation(&app, &window, &transcript, &id, ExportFormat::Markdown);
        });
    }

    {
        let (app, window) = (app.clone(), window.clone());
        settings.connect_clicked(move |_| crate::settings_view::present(&app, &window));
    }

    {
        let sidebar_column = sidebar_column.clone();
        sidebar_toggle.connect_clicked(move |button| {
            let hidden = !sidebar_column.is_visible();
            sidebar_column.set_visible(!hidden);
            let hint = if hidden {
                "Show the chats"
            } else {
                "Hide the chats"
            };
            button.set_tooltip_text(Some(hint));
            button.update_property(&[gtk4::accessible::Property::Label(hint)]);
        });
    }

    crate::theme::apply_appearance(
        <crate::theme::Appearance as crate::theme::AppearanceExt>::from_wire(
            app.setting(crate::settings_view::APPEARANCE_KEY)
                .unwrap_or_default()
                .as_deref(),
        ),
    );
    crate::theme::apply_diff_palette(
        app.setting(crate::settings_view::DIFF_PALETTE_KEY)
            .unwrap_or_default(),
    );
    whelk_server_client::apply_unit_system(
        app.setting(crate::settings_view::UNIT_SYSTEM_KEY)
            .unwrap_or_default(),
    );

    let _ = app.apply_retention(now_ms());
    reload_sidebar(&app, &sidebar);
    start_session_poll(&app, &sidebar);
    refresh_managed_policy(&app);
    {
        let app = app.clone();
        window.connect_is_active_notify(move |window| {
            if window.is_active() {
                refresh_managed_policy(&app);
            }
        });
    }
    start_away_fetch(&app, &sidebar);

    resume_armed_sessions(&app, &transcript);

    {
        let (app, sidebar) = (app.clone(), sidebar.clone());
        let pending: Rc<RefCell<Option<gtk4::glib::SourceId>>> = Rc::new(RefCell::new(None));
        search.connect_search_changed(move |entry| {
            if let Some(source) = pending.borrow_mut().take() {
                source.remove();
            }
            let query = entry.text().to_string();
            let (app, sidebar, inner) = (app.clone(), sidebar.clone(), pending.clone());
            let source = gtk4::glib::timeout_add_local_once(
                std::time::Duration::from_millis(150),
                move || {
                    inner.borrow_mut().take();
                    if query.trim().is_empty() {
                        reload_sidebar(&app, &sidebar);
                    } else {
                        show_results(&app, &sidebar, &query);
                    }
                },
            );
            *pending.borrow_mut() = Some(source);
        });
    }

    let gate = {
        let entry = entry.clone();
        let send = send.clone();
        let app = app.clone();
        move || {
            let ready = matches!(app.server(), Ok(Some(_)));
            entry.set_sensitive(ready);
            send.set_sensitive(ready);
            entry.set_placeholder_text(Some(if ready {
                "Message"
            } else {
                "Add a server before sending"
            }));
        }
    };
    gate();

    let composer_state: Rc<dyn Fn()> = {
        let (app, send, gate, typed) = (app.clone(), send.clone(), gate.clone(), entry.clone());
        Rc::new(move || {
            let running = app
                .selected
                .borrow()
                .as_deref()
                .map(|id| app.turn_is_running(id) || app.agent_turn_is_running(id))
                .unwrap_or(false);
            if running && !typed.text().trim().is_empty() {
                send.set_label("Send");
                send.set_sensitive(true);
            } else if running {
                send.set_label("Stop");
                send.set_sensitive(true);
            } else {
                send.set_label("Send");
                gate();
            }
        })
    };
    composer_state();
    {
        let composer = composer_state.clone();
        entry.connect_changed(move |_| composer());
    }

    {
        let group = gtk4::gio::SimpleActionGroup::new();
        {
            let (app, sidebar) = (app.clone(), sidebar.clone());
            let action = gtk4::gio::SimpleAction::new("conversations-changed", None);
            action.connect_activate(move |_, _| reload_sidebar(&app, &sidebar));
            group.add_action(&action);
        }
        {
            let servers = servers.clone();
            let action = gtk4::gio::SimpleAction::new("open-servers", None);
            action.connect_activate(move |_, _| servers.emit_clicked());
            group.add_action(&action);
        }
        {
            let (composer, app, transcript) =
                (composer_state.clone(), app.clone(), transcript.clone());
            let action = gtk4::gio::SimpleAction::new("turn-state-changed", None);
            action.connect_activate(move |_, _| {
                composer();
                follow_ups::drain(&app, &transcript);
                panes::refresh_beside(&app);
            });
            group.add_action(&action);
        }
        {
            let (app, sidebar, transcript, entry, composer_state) = (
                app.clone(),
                sidebar.clone(),
                transcript.clone(),
                entry.clone(),
                composer_state.clone(),
            );
            let action = gtk4::gio::SimpleAction::new("start-example", None);
            action.connect_activate(move |_, _| {
                start_example_conversation(&app, &sidebar, &transcript, &entry, &composer_state);
            });
            group.add_action(&action);
        }
        window.insert_action_group("whelk", Some(&group));
    }

    {
        let app = app.clone();
        let window = window.clone();
        let composer_state = composer_state.clone();
        servers.connect_clicked(move |_| {
            present_servers(&app, &window, {
                let composer_state = composer_state.clone();
                move || composer_state()
            })
        });
    }

    {
        let app = app.clone();
        let window = window.clone();
        usage.connect_clicked(move |_| crate::usage_view::present(&app, &window));
    }

    {
        let (app, transcript) = (app.clone(), transcript.clone());
        arm.connect_clicked(move |_| toggle_armed(&app, &transcript));
    }

    {
        let (app, window) = (app.clone(), window.clone());
        diff.connect_clicked(move |_| present_diff(&app, &window));
    }
    {
        let (app, window) = (app.clone(), window.clone());
        rewind.connect_clicked(move |_| present_rewind(&app, &window));
    }
    #[cfg(feature = "webkit")]
    {
        let (app, window) = (app.clone(), window.clone());
        artifacts.connect_clicked(move |_| crate::artifact_view::present(&app, &window));
    }
    #[cfg(not(feature = "webkit"))]
    {
        artifacts.set_sensitive(false);
        artifacts.set_tooltip_text(Some(
            "This build was compiled without WebKitGTK, so it cannot render an artifact.",
        ));
    }

    {
        let (app, window) = (app.clone(), window.clone());
        connectors.connect_clicked(move |_| present_connectors(&app, &window));
    }

    {
        let open: OpenConversation = {
            let app = app.clone();
            let transcript = transcript.clone();
            let sidebar = sidebar.clone();
            let composer_state = composer_state.clone();
            std::rc::Rc::new(move |id: &str, should_arm: bool| {
                *app.selected.borrow_mut() = Some(id.to_string());
                if should_arm {
                    auto_arm_new_conversation(&app, &transcript, id);
                }
                reload_sidebar(&app, &sidebar);
                render_transcript(&app, &transcript);
                composer_state();
            })
        };
        app.set_open_conversation(open.clone());
        let app = app.clone();
        let window = window.clone();
        presets.connect_clicked(move |_| crate::presets_view::present(&app, &window, &open));
    }

    {
        let (app, window, transcript, sidebar) = (
            app.clone(),
            window.clone(),
            transcript.clone(),
            sidebar.clone(),
        );
        sessions.connect_clicked(move |_| {
            let Some(server) = app.hubs().into_iter().next() else {
                present_failure_in(
                    &transcript,
                    "This device holds no Whelk Server, so there are no sessions to list. \
                     Open Settings, Add a server, and paste a pairing code or type its \
                     address.",
                );
                return;
            };
            let member = if server.has_api_key {
                crate::key::server_key(&server.id).ok().flatten()
            } else {
                None
            };
            let token = seat_aware(&app, &server.id, member.clone());
            let (cb_app, cb_transcript, cb_sidebar, cb_server, cb_token) = (
                app.clone(),
                transcript.clone(),
                sidebar.clone(),
                server.clone(),
                token.clone(),
            );
            crate::sessions_view::present(
                &window,
                server.base_url.clone(),
                token.clone(),
                member.clone(),
                move |summary| {
                    attach_with(
                        &cb_app,
                        &cb_transcript,
                        &cb_sidebar,
                        &cb_server,
                        cb_token.clone(),
                        summary,
                    )
                },
            );
        });
    }

    {
        let app = app.clone();
        let sidebar = sidebar.clone();
        let transcript = transcript.clone();
        let composer_state = composer_state.clone();
        new_chat.connect_clicked(move |_| {
            let now = now_ms();
            let conversation = Conversation {
                id: mint_id("conv"),
                title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
                created_at: now,
                updated_at: now,
                pinned: false,
                server_id: None,
                model_id: app.server().ok().flatten().and_then(|s| s.default_model),
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            };
            if app
                .store
                .borrow()
                .create_conversation(&conversation)
                .is_ok()
            {
                *app.selected.borrow_mut() = Some(conversation.id.clone());
                auto_arm_new_conversation(&app, &transcript, &conversation.id);
                reload_sidebar(&app, &sidebar);
                render_transcript(&app, &transcript);
                composer_state();
            }
        });
    }

    {
        let app = app.clone();
        let transcript = transcript.clone();
        let composer_state = composer_state.clone();
        let chips = chips.clone();
        let (arm, diff, connectors) = (arm.clone(), diff.clone(), connectors.clone());
        sidebar.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                if let Some(id) = unsafe { row.data::<String>("whelk-id") } {
                    let id = unsafe { id.as_ref().clone() };
                    app.set_session_panes(whelk_core::session_panes::session_panes_select(
                        app.session_panes(),
                        Some(id.clone()),
                    ));
                    panes::refresh(&app);
                    render_transcript(&app, &transcript);
                    redraw_chips(&app, Some(&id), &chips);
                    composer_state();
                    follow_ups::drain(&app, &transcript);
                    // The header follows the conversation, not the last click.
                    let armed =
                        app.armed.borrow().contains_key(&id) || reattach(&app, &transcript, &id);
                    arm.set_visible(!app.agent_servers().is_empty());
                    arm.set_tooltip_text(Some("Add a workspace"));
                    diff.set_tooltip_text(Some(if armed {
                        "Changes"
                    } else {
                        "Changes (add a workspace first)"
                    }));
                    connectors.set_tooltip_text(Some(if armed {
                        "Connectors"
                    } else {
                        "Connectors (add a workspace first)"
                    }));
                }
            }
        });
    }

    {
        let clicked = (
            app.clone(),
            entry.clone(),
            transcript.clone(),
            chips.clone(),
            composer_state.clone(),
        );
        send.connect_clicked(move |_| {
            submit(
                &clicked.0, &clicked.1, &clicked.2, &clicked.3, &clicked.4, true,
            )
        });

        let activated = (
            app.clone(),
            transcript.clone(),
            chips.clone(),
            composer_state.clone(),
        );
        entry.connect_activate(move |entry| {
            submit(
                &activated.0,
                entry,
                &activated.1,
                &activated.2,
                &activated.3,
                false,
            )
        });
    }

    {
        let action = gtk4::gio::SimpleAction::new("open-link", Some(gtk4::glib::VariantTy::STRING));
        window.add_action(&action);
        let (app, window, sidebar, transcript, entry, composer_state) = (
            app.clone(),
            window.clone(),
            sidebar.clone(),
            transcript.clone(),
            entry.clone(),
            composer_state.clone(),
        );
        action.connect_activate(move |_, parameter| {
            let Some(link) = parameter
                .and_then(|value| value.get::<String>())
                .and_then(whelk_core::link::parse_whelk_link)
            else {
                return;
            };
            let targets = LinkTargets {
                app: &app,
                window: &window,
                sidebar: &sidebar,
                transcript: &transcript,
                entry: &entry,
                composer_state: &composer_state,
            };
            targets.open(link);
        });
    }

    window.present();

    {
        let (commands, handle) = crate::tray::install();
        let (application, window, app) = (application.clone(), window.clone(), app.clone());
        let mut said = false;
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
            let _ = &handle;
            if !said {
                if let crate::tray::TrayStatus::NoWatcher
                | crate::tray::TrayStatus::Unavailable(_) = handle.status()
                {
                    eprintln!("{}", handle.status());
                    said = true;
                }
            }
            while let Ok(command) = commands.try_recv() {
                match command {
                    crate::tray::TrayCommand::Show => window.present(),
                    crate::tray::TrayCommand::QuickChat => {
                        crate::quick_chat::present(&app, &window)
                    }
                    crate::tray::TrayCommand::NewConversation => {
                        window.present();
                        application.activate_action("new-chat", None);
                    }
                    crate::tray::TrayCommand::Quit => application.quit(),
                }
            }
            gtk4::glib::ControlFlow::Continue
        });
    }

    backfill_missing_models(&app);

    let setup_done = app
        .setting(SETTING_COMPLETED_SETUP_FLOW)
        .ok()
        .flatten()
        .is_some();
    match app.server() {
        Ok(None) if !setup_done => {
            let (app_for_close, gate_for_close) = (app.clone(), composer_state.clone());
            let gate_for_finish = composer_state.clone();
            let (sidebar_for_finish, transcript_for_finish) = (sidebar.clone(), transcript.clone());
            let entry_for_finish = entry.clone();
            crate::setup_view::present(&app, &window, move || {
                gate_for_finish();
                if let Ok(None) = app_for_close.server() {
                    // Finishing without a row is allowed, and lands here rather
                    // than in a second setup surface: the Servers button is
                    // the add-a-server state.
                    present_notice_action_in(
                        &transcript_for_finish,
                        "No server yet. Add one, or paste a pairing code.",
                        NoticeAction::AddServer,
                        &app_for_close,
                    );
                    return;
                }
                land_in_a_conversation(
                    &app_for_close,
                    &sidebar_for_finish,
                    &transcript_for_finish,
                    &entry_for_finish,
                    &gate_for_close,
                );
            });
        }
        Ok(None) => present_notice_action_in(
            &transcript,
            "No server yet. Add one, or paste a pairing code.",
            NoticeAction::AddServer,
            &app,
        ),
        Ok(Some(server)) => {
            let token = crate::key::server_key(&server.id).ok().flatten();
            if let Some(sentence) =
                whelk_server_client::model_gap(&server.base_url, token.as_deref())
            {
                present_notice_action_in(&transcript, &sentence, NoticeAction::OpenSettings, &app);
            }
        }
        Err(error) => present_failure_in(&transcript, &error.to_string()),
    }
}

/// Set once the first-run flow has been finished, with or without a row, so
/// it is not shown again; the Servers dialog is where a row is added after.
pub(crate) const SETTING_COMPLETED_SETUP_FLOW: &str = "completed_setup_flow";

fn take_drops(
    app: &Rc<App>,
    conversation_id: Option<&str>,
    entry: &crate::composer::Composer,
    chips: &gtk4::Box,
    value: &gtk4::glib::Value,
) -> bool {
    let drops = crate::drag_and_drop::sort_drops(crate::drag_and_drop::dropped_items(value));
    for path in &drops.attachments {
        take_attachment(app, conversation_id, path);
    }
    if !drops.attachments.is_empty() {
        redraw_chips(app, conversation_id, chips);
    }
    for text in &drops.text {
        let (start, end) = entry.selection();
        let (edited, caret) =
            crate::drag_and_drop::insert_at_chars(&entry.text(), start, end, text);
        entry.set_text(&edited);
        entry.set_position(caret);
    }
    if !drops.text.is_empty() {
        entry.grab_focus();
    }
    !drops.attachments.is_empty() || !drops.text.is_empty()
}

fn submit(
    app: &Rc<App>,
    entry: &crate::composer::Composer,
    transcript: &gtk4::Box,
    chips: &gtk4::Box,
    composer_state: &Rc<dyn Fn()>,
    clicked: bool,
) {
    let text = entry.text().to_string();
    let shown = panes::conversation_in(app, transcript);
    let attached = shown.as_ref().is_some_and(|id| {
        app.pending
            .borrow()
            .get(id)
            .is_some_and(|files| !files.is_empty())
    });
    let empty = text.trim().is_empty() && !attached;
    if let Some(id) = shown.clone().filter(|_| empty) {
        if app.turn_is_running(&id) {
            append_events(app, &id, app.stop_turn(&id));
            redraw_transcripts(app);
            composer_state();
            return;
        }
        if clicked && app.agent_turn_is_running(&id) {
            abort_agent_turn(app, transcript, &id);
            return;
        }
    }
    if empty {
        return;
    }
    send_message(app, transcript, entry, text);
    redraw_chips(app, shown.as_deref(), chips);
    composer_state();
}

/// Why an armed conversation cannot be disarmed or deleted right now, or
/// `None` when it is idle.
fn busy_sentence(app: &Rc<App>, conversation_id: &str) -> Option<String> {
    if app.turn_is_running(conversation_id) {
        return Some("Stop the current turn before ending the agent session.".to_string());
    }
    if parked_permission(app, conversation_id).is_some() {
        return Some(
            "Answer the question the agent is waiting on before ending the agent session."
                .to_string(),
        );
    }
    None
}

fn toggle_armed(app: &Rc<App>, transcript: &gtk4::Box) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    if reattach(app, transcript, &conversation_id) {
        render_transcript(app, transcript);
        present_notice_in(transcript, "Attached to the session again.");
        return;
    }

    let Some(window) = transcript
        .root()
        .and_then(|root| root.downcast::<adw::ApplicationWindow>().ok())
    else {
        return;
    };
    let (held_app, held_transcript) = (app.clone(), transcript.clone());
    let held_id = conversation_id.clone();
    crate::arm_view::present(app, &window, &conversation_id, move |choice| {
        arm_with(&held_app, &held_transcript, &held_id, choice)
    });
}

pub(crate) struct ArmGrants {
    pub(crate) policy: Option<&'static str>,
    pub(crate) connectors: Vec<String>,
    pub(crate) memory: bool,
}

pub(crate) fn arm_grants(
    policy: &whelk_core::policy::TeamPolicy,
    kind: &str,
    picked: Option<&'static str>,
    wanted: Vec<String>,
    memory: bool,
) -> ArmGrants {
    use whelk_server_client::managed_policy::{allowed_connectors, allows_connector, capped_rung};
    ArmGrants {
        policy: if kind == crate::setup::KIND_WHELK_HUB {
            capped_rung(policy, picked)
        } else {
            picked
        },
        connectors: allowed_connectors(policy, wanted),
        memory: memory && allows_connector(policy, "memory"),
    }
}

pub(crate) fn arm_with(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    choice: crate::arm_view::ArmChoice,
) -> Result<(), String> {
    if app.arming.borrow().contains(conversation_id) {
        return Ok(());
    }

    let server = choice.server;
    let model = choice.model;
    let workspace = choice.workspace;
    let git = choice.git;

    let member = if server.has_api_key {
        crate::key::server_key(&server.id).map_err(|error| error.to_string())?
    } else {
        None
    };
    let token = seat_aware(app, &server.id, member.clone());
    let system_prompt = effective_system_prompt(app, conversation_id).map_err(|error| {
        format!("This chat's prompt could not be read ({error}), so the workspace was not added.")
    })?;
    let wanted = app
        .store
        .borrow()
        .conversation_by_id(conversation_id)
        .ok()
        .flatten()
        .map(|conversation| conversation.preset_connector_ids)
        .unwrap_or_default();
    let skills = conversation_skills(app, conversation_id);
    let grants = arm_grants(
        &app.team_policy(),
        &server.kind,
        choice.policy,
        wanted,
        conversation_memory(app, conversation_id),
    );
    let (wanted, memory_on) = (grants.connectors, grants.memory);

    app.arming.borrow_mut().insert(conversation_id.to_string());
    render_transcript(app, transcript);

    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let (
            base_url,
            token,
            member,
            workspace,
            model,
            endpoint,
            session_path,
            mcp_servers,
            skills,
            memory_on,
        ) = (
            server.base_url.clone(),
            token.clone(),
            member.clone(),
            workspace.clone(),
            model.clone(),
            choice.model_endpoint.clone(),
            whelk_core::server_kind::session_path(&server.kind).to_string(),
            choice.mcp_servers.clone(),
            skills,
            memory_on,
        );
        let policy = grants.policy;
        std::thread::spawn(move || {
            let git_ask = git.as_ref().map(|git| whelk_server_client::GitAsk {
                remote: &git.remote,
                base: &git.base,
                branch: &git.branch,
            });
            let minted = whelk_server_client::create_session_naming(
                &base_url,
                token.as_deref(),
                member.as_deref(),
                &whelk_server_client::SessionAsk {
                    workspace: &workspace,
                    model: &model,
                    model_endpoint: endpoint.as_deref(),
                    system_prompt: system_prompt.as_deref(),
                    policy,
                    mcp_servers: &mcp_servers,
                    skills: &skills,
                    git: git_ask,
                },
                &session_path,
            )
            .map_err(|end| {
                end.said()
                    .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
            })
            .inspect(|session_id| {
                enable_connectors_over_network(
                    &base_url,
                    token.as_deref(),
                    member.as_deref(),
                    session_id,
                    wanted,
                );
                if memory_on {
                    let _ = whelk_server_client::set_connector(
                        &base_url,
                        token.as_deref(),
                        member.as_deref(),
                        session_id,
                        "memory",
                        true,
                    );
                }
            });
            let _ = sender.send(minted);
        });
    }

    let (app, transcript) = (app.clone(), transcript.clone());
    let conversation_id = conversation_id.to_string();
    let token_for_arm = token;
    let member_for_arm = member;
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let minted = match receiver.try_recv() {
            Ok(minted) => minted,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The workspace could not be added. Try again.".to_string())
            }
        };
        app.arming.borrow_mut().remove(&conversation_id);
        let still_selected = app.selected.borrow().as_deref() == Some(conversation_id.as_str());
        match minted {
            Ok(session_id) => {
                write_boundary(
                    &app,
                    &conversation_id,
                    true,
                    &server.kind,
                    Some(session_id.clone()),
                    Some(server.base_url.clone()),
                    Some(workspace.clone()),
                );
                let _ = app.store.borrow().arm_conversation(
                    &conversation_id,
                    &session_id,
                    &server.kind,
                    &server.base_url,
                    &workspace,
                );
                // The workspace typed for this conversation lives on the
                // conversation's record; the server row's default stays what
                // the person set in Servers (RD-1052).
                let generation = next_generation();
                app.armed.borrow_mut().insert(
                    conversation_id.clone(),
                    ArmedSession {
                        base_url: server.base_url.clone(),
                        token: token_for_arm.clone(),
                        member: member_for_arm.clone(),
                        session_id: session_id.clone(),
                        generation,
                    },
                );
                if still_selected {
                    render_transcript(&app, &transcript);
                }
                spawn_driver(
                    &app,
                    &transcript,
                    &conversation_id,
                    &server.base_url,
                    token_for_arm.clone(),
                    member_for_arm.clone(),
                    &session_id,
                    whelk_server_client::session::FRESH,
                    generation,
                );
            }
            Err(sentence) => {
                if still_selected {
                    render_transcript(&app, &transcript);
                    present_notice_in(
                        &transcript,
                        &format!(
                            "{} opened this without a workspace, which still works. {} \
                             Start a new conversation to add a workspace.",
                            server.name, sentence
                        ),
                    );
                }
            }
        }
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}

fn enable_connectors_over_network(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    session_id: &str,
    wanted: Vec<String>,
) {
    if wanted.is_empty() {
        return;
    }
    let Ok(catalog) = whelk_server_client::connectors(base_url, token, member, session_id) else {
        return;
    };
    let turn_on = whelk_core::preset::preset_connectors_to_enable(
        wanted,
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

fn default_arm_workspace_and_model(server: &crate::store::Server) -> Option<(String, String)> {
    let workspace = server
        .workspace
        .clone()
        .map(|it| it.trim().to_string())
        .filter(|it| !it.is_empty())?;
    let model = server
        .default_model
        .clone()
        .or_else(|| server.cached_models().first().cloned())?;
    Some((workspace, model))
}

struct LinkTargets<'a> {
    app: &'a Rc<App>,
    window: &'a adw::ApplicationWindow,
    sidebar: &'a gtk4::ListBox,
    transcript: &'a gtk4::Box,
    entry: &'a crate::composer::Composer,
    composer_state: &'a Rc<dyn Fn()>,
}

impl LinkTargets<'_> {
    fn open(&self, link: whelk_core::link::WhelkLink) {
        use whelk_core::link::{LinkSettingsSection, WhelkLink};
        self.window.present();
        match link {
            WhelkLink::NewChat { text } => self.new_chat(text),
            WhelkLink::Conversation { id } => self.conversation(&id),
            WhelkLink::Settings {
                section: Some(LinkSettingsSection::Server),
            } => {
                let composer_state = self.composer_state.clone();
                present_servers(self.app, self.window, move || composer_state());
            }
            WhelkLink::Settings { section } => {
                crate::settings_view::present_at(self.app, self.window, section)
            }
        }
    }

    fn new_chat(&self, text: Option<String>) {
        let Ok(Some(server)) = self.app.server() else {
            // No model answers yet, so offer the connect route rather than
            // leave New Chat doing nothing.
            present_notice_action_in(
                self.transcript,
                "No server yet. Add one, or paste a pairing code.",
                NoticeAction::AddServer,
                self.app,
            );
            return;
        };
        let now = now_ms();
        let conversation = Conversation {
            id: mint_id("conv"),
            title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: None,
            model_id: server.default_model,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        if self
            .app
            .store
            .borrow()
            .create_conversation(&conversation)
            .is_err()
        {
            present_notice_in(
                self.transcript,
                "The new chat could not be saved. Check the disk and try again.",
            );
            return;
        }
        self.show(&conversation.id);
        if let Some(text) = text {
            self.entry.set_text(&text);
        }
        self.entry.grab_focus();
    }

    fn conversation(&self, id: &str) {
        let held = self
            .app
            .store
            .borrow()
            .conversations()
            .map(|rows| rows.iter().any(|row| row.id == id))
            .unwrap_or(false);
        if held {
            self.show(id);
        }
    }

    fn show(&self, id: &str) {
        *self.app.selected.borrow_mut() = Some(id.to_string());
        reload_sidebar(self.app, self.sidebar);
        render_transcript(self.app, self.transcript);
        (self.composer_state)();
    }
}

fn auto_arm_new_conversation(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let Some((workspace, model)) = default_arm_workspace_and_model(&server) else {
        return;
    };
    let choice = crate::arm_view::ArmChoice {
        server,
        model,
        workspace,
        model_endpoint: None,
        mcp_servers: Vec::new(),
        policy: None,
        git: None,
    };
    let _ = arm_with(app, transcript, conversation_id, choice);
}

fn attach_conversation(
    store: &mut Store,
    server: &crate::store::Server,
    summary: &whelk_server_client::HubSessionSummary,
) -> Result<(String, Option<i64>), crate::store::StoreError> {
    let model = summary.model.trim();
    store.attach_session(
        &summary.session_id,
        &server.base_url,
        crate::setup::KIND_WHELK_HUB,
        &summary.workspace,
        (!model.is_empty()).then_some(model),
        Some(&server.id),
        now_ms(),
    )
}

pub(crate) fn attach_with(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    sidebar: &gtk4::ListBox,
    server: &crate::store::Server,
    token: Option<String>,
    summary: &whelk_server_client::HubSessionSummary,
) -> Result<(), String> {
    let (conversation_id, cursor) = {
        let mut store = app.store.borrow_mut();
        attach_conversation(&mut store, server, summary).map_err(|error| error.to_string())?
    };

    let member = if server.has_api_key {
        crate::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let generation = next_generation();
    app.armed.borrow_mut().insert(
        conversation_id.clone(),
        ArmedSession {
            base_url: server.base_url.clone(),
            token: token.clone(),
            member: member.clone(),
            session_id: summary.session_id.clone(),
            generation,
        },
    );
    *app.selected.borrow_mut() = Some(conversation_id.clone());
    reload_sidebar(app, sidebar);
    render_transcript(app, transcript);
    spawn_driver(
        app,
        transcript,
        &conversation_id,
        &server.base_url,
        token,
        member,
        &summary.session_id,
        cursor.unwrap_or(whelk_server_client::session::FRESH),
        generation,
    );
    Ok(())
}

pub fn resume_armed_sessions(app: &Rc<App>, transcript: &gtk4::Box) {
    let Ok(rows) = app.store.borrow().armed_conversations() else {
        return;
    };
    for row in rows {
        attach_row(app, transcript, &row);
    }
}

/// Re-attaches a conversation the record still holds as armed but whose
/// driver has stopped (a dropped stream, a failed write). The record is the
/// truth: while it says armed, a message goes to the agent session, never to
/// a plain chat server behind an ARMED badge.
fn reattach(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str) -> bool {
    if app.armed.borrow().contains_key(conversation_id) {
        return true;
    }
    let Ok(rows) = app.store.borrow().armed_conversations() else {
        return false;
    };
    let Some(row) = rows
        .into_iter()
        .find(|row| row.conversation_id == conversation_id)
    else {
        return false;
    };
    attach_row(app, transcript, &row)
}

fn attach_row(app: &Rc<App>, transcript: &gtk4::Box, row: &whelk_record::store::ArmedRow) -> bool {
    {
        let Some(host) = row.host.clone() else {
            return false;
        };
        let server_row = app
            .store
            .borrow()
            .servers()
            .ok()
            .and_then(|rows| rows.into_iter().find(|row| row.base_url == host));
        let member = server_row.as_ref().and_then(|row| {
            if row.has_api_key {
                crate::key::server_key(&row.id).ok().flatten()
            } else {
                None
            }
        });
        let token = server_row
            .as_ref()
            .and_then(|row| seat_aware(app, &row.id, member.clone()));

        let generation = next_generation();
        app.armed.borrow_mut().insert(
            row.conversation_id.clone(),
            ArmedSession {
                base_url: host.clone(),
                token: token.clone(),
                member: member.clone(),
                session_id: row.session_id.clone(),
                generation,
            },
        );
        spawn_driver(
            app,
            transcript,
            &row.conversation_id,
            &host,
            token,
            member,
            &row.session_id,
            row.cursor.unwrap_or(whelk_server_client::session::FRESH),
            generation,
        );
        true
    }
}

/// A channel the main loop is woken by. A worker thread sends on a std
/// channel (the hub client's driver takes one, and the chat stream was
/// written to one); this forwards each message into a channel a future can
/// await, so the main loop runs when something arrived rather than on a
/// timer that used to fire every 40 ms for the life of a stream (RD-838).
fn woken<T: Send + 'static>(
    receiver: std::sync::mpsc::Receiver<T>,
) -> tokio::sync::mpsc::UnboundedReceiver<T> {
    let (sender, woken) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(message) = receiver.recv() {
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    woken
}

#[allow(clippy::too_many_arguments)]
fn spawn_driver(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    base_url: &str,
    token: Option<String>,
    member: Option<String>,
    session_id: &str,
    since: i64,
    generation: u64,
) {
    let conversation_id = conversation_id.to_string();
    let session_id = session_id.to_string();
    let base = base_url.to_string();
    let (updates, update_receiver) = std::sync::mpsc::channel();
    let (written, written_receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        whelk_server_client::session::drive(
            base,
            token,
            member,
            session_id,
            since,
            updates,
            written_receiver,
            || now_ms().max(0) as u64,
        );
    });

    let (app, transcript) = (app.clone(), transcript.clone());
    let mut woken = woken(update_receiver);
    gtk4::glib::spawn_future_local(async move {
        while let Some(update) = woken.recv().await {
            let still_ours = app
                .armed
                .borrow()
                .get(&conversation_id)
                .is_some_and(|armed| armed.generation == generation);
            if !still_ours {
                return;
            }
            match update {
                whelk_server_client::session::AgentUpdate::Write { events, cursor } => {
                    let events = {
                        let store = app.store.borrow();
                        store
                            .with_follow_ups(&conversation_id, events.clone())
                            .unwrap_or(events)
                    };
                    let rows: Vec<(String, String)> = events
                        .into_iter()
                        .map(|event| {
                            let kind = serde_json::from_str::<serde_json::Value>(&event)
                                .ok()
                                .and_then(|v| {
                                    v.get("type").and_then(|t| t.as_str()).map(String::from)
                                })
                                .unwrap_or_else(|| "unknown".to_string());
                            (kind, event)
                        })
                        .collect();
                    let landed = app
                        .store
                        .borrow_mut()
                        .append_batch(&conversation_id, now_ms(), &rows)
                        .is_ok();
                    if landed {
                        if let Some(cursor) = cursor {
                            let _ = app
                                .store
                                .borrow()
                                .set_agent_cursor(&conversation_id, cursor);
                        }
                    }
                    let _ = written.send(landed);
                    if panes::is_shown(&app, &conversation_id) {
                        redraw_transcripts(&app);
                    }
                    let parked = parked_permission(&app, &conversation_id);

                    note_parked(&app, &conversation_id, parked.as_ref());
                    match parked {
                        Some(request) => {
                            notify_permission_parked(&app, &transcript, &conversation_id, &request)
                        }
                        None => withdraw_permission_notice(&transcript, &conversation_id),
                    }
                }
                whelk_server_client::session::AgentUpdate::Reconnecting {
                    failures,
                    after_millis,
                } => {
                    for shown in panes::transcripts_showing(&app, &conversation_id) {
                        present_notice_in(&shown, &reconnecting_sentence(failures, after_millis));
                    }
                }
                whelk_server_client::session::AgentUpdate::Connected => {
                    for shown in panes::transcripts_showing(&app, &conversation_id) {
                        present_notice_in(&shown, "Connected to the server again.");
                    }
                }
                whelk_server_client::session::AgentUpdate::Stopped { transport, tail } => {
                    let showing = panes::transcripts_showing(&app, &conversation_id);
                    let terminal = stop_is_terminal(transport.as_ref(), tail);

                    if let Some(reason) = tail {
                        let row = tail_stop_row(reason);
                        let _ = app.store.borrow_mut().append_batch(
                            &conversation_id,
                            now_ms(),
                            std::slice::from_ref(&row),
                        );
                    }

                    app.armed.borrow_mut().remove(&conversation_id);

                    if terminal {
                        let harness = armed_harness(&app, &conversation_id);
                        let _ = app.store.borrow().disarm_conversation(&conversation_id);
                        write_boundary(&app, &conversation_id, false, &harness, None, None, None);
                    }

                    for shown in showing {
                        if let Some(end) = transport.as_ref() {
                            present_failure_in(&shown, &whelk_server_client::sentence_for_end(end));
                        }
                        render_transcript(&app, &shown);
                    }
                    return;
                }
            }
        }
    });
}

pub(crate) const IMAGES_WITHHELD: &str = "The model of this session takes text only, so the \
     images were not sent. Pick a model that takes images with /model, or describe the picture.";

pub(crate) fn turn_images(attachments: &[whelk_record::attachment::Attachment]) -> Vec<String> {
    attachments
        .iter()
        .filter(|it| it.kind.is_image_part())
        .map(|it| it.data_url())
        .collect()
}

pub(crate) fn reconnecting_sentence(failures: u32, after_millis: u64) -> String {
    format!(
        "The server is not answering. Whelk tries again in {} s (try {}), and keeps the session.",
        after_millis.div_ceil(1000),
        failures + 1
    )
}

pub(crate) fn stop_is_terminal(
    transport: Option<&whelk_server_client::HubStreamEnd>,
    tail: Option<whelk_core::session_tail::TailStopReason>,
) -> bool {
    matches!(
        transport,
        Some(whelk_server_client::HubStreamEnd::SessionGone { .. })
    ) || matches!(
        tail,
        Some(whelk_core::session_tail::TailStopReason::UndecodableFrame)
    )
}

pub(crate) fn tail_stop_row(reason: whelk_core::session_tail::TailStopReason) -> (String, String) {
    let event = whelk_core::session_tail::tail_stopped_event_json(reason);
    let kind = serde_json::from_str::<serde_json::Value>(&event)
        .ok()
        .and_then(|value| value.get("type").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_else(|| "unknown".to_string());
    (kind, event)
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn an_armed_turn_carries_its_images_as_data_urls_and_leaves_documents_out() {
        let attached = |kind, mime: &str| whelk_record::attachment::Attachment {
            kind,
            mime_type: mime.to_string(),
            filename: None,
            bytes: vec![1, 2, 3],
        };
        let images = turn_images(&[
            attached(whelk_core::document::DocumentKind::Text, "text/plain"),
            attached(whelk_core::document::DocumentKind::Image, "image/png"),
        ]);
        assert_eq!(images, vec!["data:image/png;base64,AQID".to_string()]);
    }

    #[test]
    fn a_gone_session_ends_the_armed_state_and_a_dropped_transport_does_not() {
        assert!(
            stop_is_terminal(
                Some(&whelk_server_client::HubStreamEnd::SessionGone { said: None }),
                None,
            ),
            "a session the server no longer holds ends the armed state"
        );

        assert!(
            !stop_is_terminal(
                Some(&whelk_server_client::HubStreamEnd::Unreachable {
                    detail: "reset".to_string(),
                }),
                None,
            ),
            "a dropped transport keeps the record armed"
        );

        assert!(
            stop_is_terminal(
                None,
                Some(whelk_core::session_tail::TailStopReason::UndecodableFrame),
            ),
            "a frame this build cannot read ends the armed state"
        );

        assert!(
            !stop_is_terminal(None, None),
            "an unexplained stop keeps the record armed"
        );
    }

    #[test]
    fn a_tail_stop_is_appended_as_a_recorded_armed_tail_stopped_event() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("whelk-linux-tail-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("tail-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        let mut store = crate::store::Store::open(&path, "test-key").expect("opens");
        store
            .create_conversation(&crate::store::Conversation {
                id: "c-tail".to_string(),
                title: "A conversation".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("creates the conversation");

        let (kind, event) = tail_stop_row(whelk_core::session_tail::TailStopReason::HubUnreachable);
        assert_eq!(kind, "error", "the recorded row is an error event");
        store
            .append_batch("c-tail", 2, std::slice::from_ref(&(kind, event)))
            .expect("appends the tail-stop row");

        let events = store.events("c-tail").expect("reads the record");
        assert!(
            events
                .iter()
                .any(|row| row.payload.contains("armed_tail_stopped")),
            "the tail stop lands in the record as a permanent armed_tail_stopped event"
        );
    }
}

fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn armed_harness(app: &Rc<App>, conversation_id: &str) -> String {
    app.store
        .borrow()
        .armed_conversations()
        .ok()
        .into_iter()
        .flatten()
        .find(|row| row.conversation_id == conversation_id)
        .and_then(|row| row.harness)
        .unwrap_or_else(|| crate::setup::KIND_WHELK_HUB.to_string())
}

fn write_boundary(
    app: &Rc<App>,
    conversation_id: &str,
    armed: bool,
    harness: &str,
    session_id: Option<String>,
    host: Option<String>,
    workspace: Option<String>,
) {
    let event = whelk_server_client::session::boundary(
        armed,
        Some(harness.to_string()),
        session_id,
        host,
        workspace,
    );
    if let Ok(payload) = serde_json::to_string(&event) {
        let _ =
            app.store
                .borrow_mut()
                .append(conversation_id, event.type_tag(), now_ms(), &payload);
    }
}

fn present_diff(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(&conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        gtk4::AlertDialog::builder()
            .message("Add a workspace to this chat to see the working tree its agent is changing.")
            .build()
            .show(Some(parent.upcast_ref::<gtk4::Window>()));
        return;
    };

    crate::changes_view::present(
        parent,
        whelk_server_client::changes::Target {
            base,
            token,
            member,
            session: session_id,
        },
    );
}

fn present_rewind(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(&conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        gtk4::AlertDialog::builder()
            .message("Add a workspace to this chat to rewind its workspace to a checkpoint.")
            .build()
            .show(Some(parent.upcast_ref::<gtk4::Window>()));
        return;
    };

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Rewind to checkpoint")
        .default_width(520)
        .default_height(480)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.append(&gtk4::Label::new(Some("Reading the checkpoints…")));

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();

    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let (base, token, member, session_id) = (
            base.clone(),
            token.clone(),
            member.clone(),
            session_id.clone(),
        );
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::list_checkpoints(
                &base,
                token.as_deref(),
                member.as_deref(),
                &session_id,
            ));
        });
    }

    let body = body.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let Ok(answer) = receiver.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        match answer {
            Err(end) => {
                let label = gtk4::Label::new(Some(&whelk_server_client::sentence_for_end(&end)));
                label.add_css_class("whelk-failure");
                label.set_wrap(true);
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(checkpoints) if checkpoints.is_empty() => {
                let label = gtk4::Label::new(Some("No checkpoint to rewind to."));
                label.add_css_class("whelk-meta");
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(checkpoints) => {
                let warning = gtk4::Label::new(Some(
                    "Rewinding discards changes made since the checkpoint.",
                ));
                warning.add_css_class("whelk-prose");
                warning.set_wrap(true);
                warning.set_xalign(0.0);
                body.append(&warning);
                let status = gtk4::Label::new(None);
                status.add_css_class("whelk-meta");
                status.set_wrap(true);
                status.set_xalign(0.0);
                status.set_visible(false);
                for (index, checkpoint) in checkpoints.iter().enumerate().rev() {
                    body.append(&checkpoint_row(
                        &base,
                        token.clone(),
                        member.clone(),
                        &session_id,
                        index,
                        checkpoint,
                        &status,
                    ));
                }
                body.append(&status);
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn checkpoint_row(
    base: &str,
    token: Option<String>,
    member: Option<String>,
    session_id: &str,
    index: usize,
    checkpoint: &whelk_server_client::Checkpoint,
    status: &gtk4::Label,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");

    let label_text = if checkpoint.label.trim().is_empty() {
        format!("Turn {}", checkpoint.turn)
    } else {
        checkpoint.label.clone()
    };
    let name = gtk4::Label::new(Some(&label_text));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_wrap(true);
    row.append(&name);

    let button = gtk4::Button::with_label("Rewind");
    button.set_valign(gtk4::Align::Center);
    {
        let (base, session_id) = (base.to_string(), session_id.to_string());
        let (status, label_text) = (status.clone(), label_text.clone());
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            status.remove_css_class("whelk-failure");
            status.set_text("Rewinding…");
            status.set_visible(true);

            let (base, session_id, token, member) = (
                base.clone(),
                session_id.clone(),
                token.clone(),
                member.clone(),
            );
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(whelk_server_client::rewind(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &session_id,
                    index,
                ));
            });

            let (button, status, label_text) = (button.clone(), status.clone(), label_text.clone());
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
                let Ok(answer) = receiver.try_recv() else {
                    return gtk4::glib::ControlFlow::Continue;
                };
                match answer {
                    Ok(()) => {
                        status.remove_css_class("whelk-failure");
                        status.set_text(&format!("Rewound to {label_text}."));
                    }
                    Err(end) => {
                        status.add_css_class("whelk-failure");
                        status.set_text(&whelk_server_client::sentence_for_end(&end));
                    }
                }
                button.set_sensitive(true);
                gtk4::glib::ControlFlow::Break
            });
        });
    }
    row.append(&button);
    row
}

fn add_to_session_row(label: &str) -> gtk4::Button {
    let row = gtk4::Button::with_label(label);
    row.add_css_class("flat");
    row.set_halign(gtk4::Align::Start);
    row
}

fn choose_attachment(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    chips: &gtk4::Box,
    images_only: bool,
) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let dialog = gtk4::FileDialog::new();
    dialog.set_title("Attach a file");
    if images_only {
        let filter = gtk4::FileFilter::new();
        filter.add_pixbuf_formats();
        dialog.set_default_filter(Some(&filter));
    }
    let app = app.clone();
    let chips = chips.clone();
    dialog.open(Some(window), gtk4::gio::Cancellable::NONE, move |answer| {
        if let Ok(file) = answer {
            if let Some(path) = file.path() {
                take_attachment(&app, Some(conversation_id.as_str()), &path);
                redraw_chips(&app, Some(conversation_id.as_str()), &chips);
            }
        }
    });
}

fn add_to_session_button(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    transcript: &gtk4::Box,
    chips: &gtk4::Box,
) -> gtk4::MenuButton {
    let button = gtk4::MenuButton::new();
    button.set_icon_name("list-add-symbolic");
    button.set_tooltip_text(Some("Add to session"));

    let popover = gtk4::Popover::new();
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

    let camera = add_to_session_row("Camera");
    #[cfg(target_os = "linux")]
    {
        let (app, window, chips, popover) =
            (app.clone(), window.clone(), chips.clone(), popover.clone());
        camera.connect_clicked(move |_| {
            popover.popdown();
            let Some(conversation_id) = app.selected.borrow().clone() else {
                return;
            };
            let app = app.clone();
            let chips = chips.clone();
            let on_capture: std::rc::Rc<dyn Fn(std::path::PathBuf)> =
                std::rc::Rc::new(move |path| {
                    take_attachment(&app, Some(conversation_id.as_str()), &path);
                    redraw_chips(&app, Some(conversation_id.as_str()), &chips);
                });
            crate::camera::present_camera(&window, on_capture);
        });
    }
    #[cfg(not(target_os = "linux"))]
    camera.set_sensitive(false);
    list.append(&camera);

    let photos = add_to_session_row("Photo Library");
    {
        let (app, window, chips, popover) =
            (app.clone(), window.clone(), chips.clone(), popover.clone());
        photos.connect_clicked(move |_| {
            popover.popdown();
            choose_attachment(&app, &window, &chips, true);
        });
    }
    list.append(&photos);

    let files = add_to_session_row("Files");
    {
        let (app, window, chips, popover) =
            (app.clone(), window.clone(), chips.clone(), popover.clone());
        files.connect_clicked(move |_| {
            popover.popdown();
            choose_attachment(&app, &window, &chips, false);
        });
    }
    list.append(&files);

    let workspace = add_to_session_row("Add a workspace");
    {
        let (app, transcript, popover) = (app.clone(), transcript.clone(), popover.clone());
        workspace.connect_clicked(move |_| {
            popover.popdown();
            toggle_armed(&app, &transcript);
        });
    }
    list.append(&workspace);

    let permission = add_to_session_row("Permission");
    {
        let (app, transcript, popover) = (app.clone(), transcript.clone(), popover.clone());
        permission.connect_clicked(move |_| {
            popover.popdown();
            toggle_armed(&app, &transcript);
        });
    }
    list.append(&permission);

    let connectors = add_to_session_row("Connectors");
    {
        let (app, window, popover) = (app.clone(), window.clone(), popover.clone());
        connectors.connect_clicked(move |_| {
            popover.popdown();
            present_connectors(&app, &window);
        });
    }
    list.append(&connectors);

    let devices = add_to_session_row("Devices");
    {
        let (app, window, popover) = (app.clone(), window.clone(), popover.clone());
        devices.connect_clicked(move |_| {
            popover.popdown();
            present_devices(&app, &window);
        });
    }
    list.append(&devices);

    let skills = add_to_session_row("Skills");
    {
        let (app, window, popover) = (app.clone(), window.clone(), popover.clone());
        skills.connect_clicked(move |_| {
            popover.popdown();
            present_skills(&app, &window);
        });
    }
    list.append(&skills);

    let memory = add_to_session_row("Memory");
    {
        let (app, window, popover) = (app.clone(), window.clone(), popover.clone());
        memory.connect_clicked(move |_| {
            popover.popdown();
            present_memory(&app, &window);
        });
    }
    list.append(&memory);

    let research = add_to_session_row("Research");
    research.set_sensitive(false);
    list.append(&research);

    popover.set_child(Some(&list));
    button.set_popover(Some(&popover));
    button
}

fn present_devices(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let armed = app
        .armed
        .borrow()
        .get(&conversation_id)
        .map(|armed| (armed.base_url.clone(), armed.token.clone()));
    let target = armed.or_else(|| {
        unarmed_connector_target(app, &conversation_id).map(|(base, token, _, _)| (base, token))
    });
    let Some((base, token)) = target else {
        let ask = adw::MessageDialog::new(
            Some(parent),
            Some("Devices need your server"),
            Some("Add a Whelk Server in Settings. The devices it can wake for this session appear here."),
        );
        ask.add_response("close", "Close");
        ask.set_close_response("close");
        ask.present();
        return;
    };

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Devices")
        .default_width(480)
        .default_height(420)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);
    let intro = gtk4::Label::new(Some("The devices this server can wake for the session."));
    intro.add_css_class("whelk-meta");
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    body.append(&intro);
    body.append(&gtk4::Label::new(Some("Reading the device list…")));

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::devices::list(&base, token.as_deref()));
    });

    let body = body.clone();
    let intro = intro.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let Ok(answer) = receiver.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        body.append(&intro);
        match answer {
            Err(end) => {
                let label = gtk4::Label::new(Some(&whelk_server_client::sentence_for_end(&end)));
                label.add_css_class("whelk-failure");
                label.set_wrap(true);
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(devices) if devices.is_empty() => {
                let label = gtk4::Label::new(Some("No device has turned on wake for this server."));
                label.add_css_class("whelk-meta");
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(devices) => {
                for device in devices {
                    body.append(&device_row(&device));
                }
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn device_row(device: &whelk_server_client::devices::DeviceSummary) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(Some(device.kind.label()));
    title.set_xalign(0.0);
    row.append(&title);
    let when = gtk4::glib::DateTime::from_unix_local(device.registered_at)
        .ok()
        .and_then(|date| date.format("%b %-e, %Y").ok())
        .map(|formatted| format!("{} · added {}", device.bundle_id, formatted))
        .unwrap_or_else(|| device.bundle_id.clone());
    let meta = gtk4::Label::new(Some(when.trim_start_matches(" · ")));
    meta.add_css_class("whelk-meta");
    meta.set_xalign(0.0);
    row.append(&meta);
    row
}

fn present_skills(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let armed = app
        .armed
        .borrow()
        .get(&conversation_id)
        .map(|armed| (armed.base_url.clone(), armed.token.clone()));
    let target = armed.or_else(|| {
        unarmed_connector_target(app, &conversation_id).map(|(base, token, _, _)| (base, token))
    });
    let Some((base, token)) = target else {
        let ask = adw::MessageDialog::new(
            Some(parent),
            Some("Skills need your server"),
            Some("Add a Whelk Server in Settings. The skills it offers appear here."),
        );
        ask.add_response("close", "Close");
        ask.set_close_response("close");
        ask.present();
        return;
    };

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Skills")
        .default_width(520)
        .default_height(560)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);
    let intro = gtk4::Label::new(Some(
        "Turn on the skills for this session. Skills apply when the session starts.",
    ));
    intro.add_css_class("whelk-meta");
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    body.append(&intro);
    body.append(&gtk4::Label::new(Some("Reading the skills…")));

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();

    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let (base, token) = (base.clone(), token.clone());
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::skills::list(&base, token.as_deref()));
        });
    }

    let app = app.clone();
    let body = body.clone();
    let intro = intro.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let Ok(answer) = receiver.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        body.append(&intro);
        match answer {
            Err(end) => {
                let label = gtk4::Label::new(Some(&whelk_server_client::sentence_for_end(&end)));
                label.add_css_class("whelk-failure");
                label.set_wrap(true);
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(skills) if skills.is_empty() => {
                let label = gtk4::Label::new(Some("This server offers no skills."));
                label.add_css_class("whelk-meta");
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(skills) => {
                let chosen = std::rc::Rc::new(std::cell::RefCell::new(conversation_skills(
                    &app,
                    &conversation_id,
                )));
                for skill in skills {
                    body.append(&skill_row(&app, &conversation_id, &chosen, &skill));
                }
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn skill_row(
    app: &Rc<App>,
    conversation_id: &str,
    chosen: &std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    skill: &whelk_server_client::skills::SkillSummary,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let check = gtk4::CheckButton::new();
    check.set_active(chosen.borrow().iter().any(|id| id == &skill.id));
    {
        let (app, conversation_id, chosen, id) = (
            app.clone(),
            conversation_id.to_string(),
            chosen.clone(),
            skill.id.clone(),
        );
        check.connect_toggled(move |check| {
            {
                let mut chosen = chosen.borrow_mut();
                chosen.retain(|known| known != &id);
                if check.is_active() {
                    chosen.push(id.clone());
                }
            }
            set_conversation_skills(&app, &conversation_id, &chosen.borrow());
        });
    }
    row.append(&check);

    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(Some(&skill.name));
    title.set_xalign(0.0);
    text.append(&title);
    if !skill.description.is_empty() {
        let meta = gtk4::Label::new(Some(&skill.description));
        meta.add_css_class("whelk-meta");
        meta.set_xalign(0.0);
        meta.set_wrap(true);
        text.append(&meta);
    }
    row.append(&text);
    row
}

fn present_memory(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let armed = app.armed.borrow().get(&conversation_id).map(|armed| {
        (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        )
    });

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Memory")
        .default_width(420)
        .default_height(220)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let label = gtk4::Label::new(Some("Use memory for this session"));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    row.append(&label);
    let switch = gtk4::Switch::new();
    switch.set_active(conversation_memory(app, &conversation_id));
    switch.set_valign(gtk4::Align::Center);
    row.append(&switch);
    body.append(&row);

    let note = gtk4::Label::new(Some(
        "The agent reads its saved memory when memory is on. Turn it off to keep this session \
         from using memory.",
    ));
    note.add_css_class("whelk-meta");
    note.set_xalign(0.0);
    note.set_wrap(true);
    body.append(&note);

    let policy = app.team_policy();
    if !whelk_server_client::managed_policy::allows_connector(&policy, "memory") {
        switch.set_active(false);
        switch.set_sensitive(false);
        note.set_text(&whelk_server_client::managed_policy::connectors_limited(
            &whelk_server_client::managed_policy::owner(&policy),
        ));
    }

    {
        let (app, conversation_id) = (app.clone(), conversation_id.clone());
        switch.connect_active_notify(move |switch| {
            let on = switch.is_active();
            set_conversation_memory(&app, &conversation_id, on);
            if let Some((base_url, token, member, session_id)) = &armed {
                let _ = whelk_server_client::set_connector(
                    base_url,
                    token.as_deref(),
                    member.as_deref(),
                    session_id,
                    "memory",
                    on,
                );
            }
        });
    }

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&body);
    window.set_content(Some(&layout));
    window.present();
}

fn present_connectors(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    let policy = app.team_policy();
    let wanted = app
        .store
        .borrow()
        .conversation_by_id(&conversation_id)
        .ok()
        .flatten()
        .map(|conversation| conversation.preset_connector_ids)
        .unwrap_or_default();
    let armed = app.armed.borrow().get(&conversation_id).map(|armed| {
        (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            Some(armed.session_id.clone()),
        )
    });
    let Some((base, token, member, session_id)) =
        armed.or_else(|| unarmed_connector_target(app, &conversation_id))
    else {
        let ask = adw::MessageDialog::new(
            Some(parent),
            Some("Connectors run on your server"),
            Some("Add a Whelk Server in Settings, and the connectors it offers appear here."),
        );
        ask.add_response("close", "Close");
        ask.set_close_response("close");
        ask.present();
        return;
    };

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Connectors")
        .default_width(520)
        .default_height(560)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.append(&gtk4::Label::new(Some("Reading the catalog…")));

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    if let Some(limited) = whelk_server_client::managed_policy::connectors_notice(&policy) {
        let notice = gtk4::Label::new(Some(&limited));
        notice.add_css_class("whelk-meta");
        notice.set_wrap(true);
        notice.set_xalign(0.0);
        notice.set_margin_start(24);
        notice.set_margin_end(24);
        notice.set_margin_top(12);
        layout.append(&notice);
    }
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();

    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let (base, token, member, session_id) = (
            base.clone(),
            token.clone(),
            member.clone(),
            session_id.clone(),
        );
        std::thread::spawn(move || {
            // Armed, the session's own list, with what is on for it. Not
            // armed, the server's catalog: what it offers, read without a
            // session (RD-896).
            let _ = sender.send(match session_id.as_deref() {
                Some(session_id) => whelk_server_client::connectors(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    session_id,
                ),
                None => {
                    whelk_server_client::hub_catalog(&base, token.as_deref(), member.as_deref())
                        .map(|connectors| whelk_server_client::ConnectorCatalog {
                            connectors,
                            unreadable: 0,
                        })
                }
            });
        });
    }
    let (mcp_sender, mcp_receiver) = std::sync::mpsc::channel();
    {
        let (base, token, member) = (base.clone(), token.clone(), member.clone());
        std::thread::spawn(move || {
            let _ = mcp_sender.send(whelk_server_client::mcp_servers(
                &base,
                token.as_deref(),
                member.as_deref(),
            ));
        });
    }
    let body = body.clone();
    let mut mcp_receiver = Some(mcp_receiver);
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let Ok(answer) = receiver.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        let answer = answer.map(|catalog| whelk_server_client::allowed_by(catalog, &policy));
        match answer {
            Err(end) => {
                let label = gtk4::Label::new(Some(&whelk_server_client::sentence_for_end(&end)));
                label.add_css_class("whelk-failure");
                label.set_wrap(true);
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(catalog) if catalog.connectors.is_empty() && catalog.unreadable == 0 => {
                let label = gtk4::Label::new(Some("This server offers no connectors."));
                label.add_css_class("whelk-meta");
                label.set_xalign(0.0);
                body.append(&label);
            }
            Ok(catalog) => {
                let candidates: Vec<whelk_core::preset::PresetConnectorCandidate> = catalog
                    .connectors
                    .iter()
                    .map(|connector| whelk_core::preset::PresetConnectorCandidate {
                        id: connector.id.clone(),
                        badged: connector.badged,
                        enabled: connector.enabled,
                    })
                    .collect();
                let left_off: std::collections::HashSet<String> =
                    whelk_core::preset::preset_connectors_left_off(
                        wanted.clone(),
                        candidates.clone(),
                    )
                    .into_iter()
                    .collect();
                let not_offered =
                    whelk_core::preset::preset_connectors_not_offered(wanted.clone(), candidates);

                if session_id.is_none() {
                    let label = gtk4::Label::new(Some(
                        "This conversation has no workspace, so these are what the server offers. \
                         Add a workspace, and each can be turned on for it.",
                    ));
                    label.add_css_class("whelk-prose");
                    label.set_wrap(true);
                    label.set_xalign(0.0);
                    body.append(&label);
                }
                for connector in &catalog.connectors {
                    body.append(&connector_row(
                        &base,
                        token.clone(),
                        member.clone(),
                        session_id.as_deref(),
                        connector,
                        left_off.contains(&connector.id),
                    ));
                }
                if !not_offered.is_empty() {
                    let label = gtk4::Label::new(Some(&format!(
                        "This conversation's preset also asked for {}, which this server does not \
                         offer.",
                        not_offered.join(", ")
                    )));
                    label.add_css_class("whelk-prose");
                    label.set_wrap(true);
                    label.set_xalign(0.0);
                    body.append(&label);
                }
                if catalog.unreadable > 0 {
                    let label = gtk4::Label::new(Some(&format!(
                        "{} more could not be read, because the server described them in a way this \
                         build does not know.",
                        catalog.unreadable
                    )));
                    label.add_css_class("whelk-failure");
                    label.set_wrap(true);
                    label.set_xalign(0.0);
                    body.append(&label);
                }
            }
        }
        if let Some(mcp_receiver) = mcp_receiver.take() {
            let body = body.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
                let Ok(answer) = mcp_receiver.try_recv() else {
                    return gtk4::glib::ControlFlow::Continue;
                };
                if let Ok(servers) = answer {
                    append_mcp_servers(&body, &servers);
                }
                gtk4::glib::ControlFlow::Break
            });
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn append_mcp_servers(body: &gtk4::Box, servers: &[whelk_server_client::NamedMcpServer]) {
    if servers.is_empty() {
        return;
    }
    let heading = gtk4::Label::new(Some("MCP SERVERS"));
    heading.add_css_class("whelk-label");
    heading.set_xalign(0.0);
    heading.set_margin_top(8);
    body.append(&heading);
    let note = gtk4::Label::new(Some(
        "Each server adds its tools to this session. A tool the server marks read only is a free read. Each other tool asks.",
    ));
    note.add_css_class("whelk-prose");
    note.set_wrap(true);
    note.set_xalign(0.0);
    body.append(&note);
    for server in servers {
        let row = gtk4::Label::new(Some(&format!(
            "{} {}",
            if server.healthy { "on " } else { "off" },
            server.name
        )));
        row.add_css_class(if server.healthy {
            "whelk-prose"
        } else {
            "whelk-meta"
        });
        row.set_xalign(0.0);
        body.append(&row);
        if let Some(problem) = &server.problem {
            let why = gtk4::Label::new(Some(problem));
            why.add_css_class("whelk-meta");
            why.set_wrap(true);
            why.set_xalign(0.0);
            body.append(&why);
        }
    }
}

/// Base URL, token, member, and the session when armed.
type ConnectorTarget = (String, Option<String>, Option<String>, Option<String>);

/// The server a plain conversation would arm against, so its connectors can
/// be read without a session (RD-896): the conversation's own row when it
/// is a Whelk Server, else the first one. The token and member are what
/// arming would send.
fn unarmed_connector_target(app: &Rc<App>, conversation_id: &str) -> Option<ConnectorTarget> {
    let own = {
        let store = app.store.borrow();
        store
            .conversation_by_id(conversation_id)
            .ok()
            .flatten()
            .and_then(|conversation| conversation.server_id)
            .and_then(|id| store.server_by_id(&id).ok().flatten())
            .filter(|server| server.kind == crate::setup::KIND_WHELK_HUB)
    };
    let server = own.or_else(|| app.hubs().into_iter().next())?;
    let member = if server.has_api_key {
        crate::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(app, &server.id, member.clone());
    Some((server.base_url, token, member, None))
}

fn connector_reach(connector: &whelk_server_client::Connector) -> Option<String> {
    whelk_core::connector_egress::connector_egress_copy(connector.egress.clone())
        .map(|copy| format!("{}. {}", copy.label, copy.sentence))
}

fn connector_reach_label(connector: &whelk_server_client::Connector) -> Option<String> {
    whelk_core::connector_egress::connector_egress_copy(connector.egress.clone())
        .map(|copy| copy.label)
}

fn access_choice(
    base: &str,
    token: Option<String>,
    member: Option<String>,
    id: &str,
    access: &str,
    state: &gtk4::Label,
) -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let values = ["read", "write"];
    let labels = values.map(whelk_core::connector_egress::access_label);
    let choice = gtk4::DropDown::from_strings(&labels);
    choice.set_halign(gtk4::Align::Start);
    choice.set_selected(values.iter().position(|v| *v == access).unwrap_or(1) as u32);
    choice.set_tooltip_text(Some("Access"));
    let (base, id, state) = (base.to_string(), id.to_string(), state.clone());
    choice.connect_selected_notify(move |choice| {
        let wanted = values[(choice.selected() as usize).min(1)];
        let (base, id, token, member) = (base.clone(), id.clone(), token.clone(), member.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::set_access(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
                wanted,
            ));
        });
        let state = state.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            let Ok(answer) = receiver.try_recv() else {
                return gtk4::glib::ControlFlow::Continue;
            };
            if let Err(end) = answer {
                state.set_text(&whelk_server_client::sentence_for_end(&end));
                state.add_css_class("whelk-failure");
            }
            gtk4::glib::ControlFlow::Break
        });
    });
    column.append(&choice);
    let note = gtk4::Label::new(Some(whelk_core::connector_egress::ACCESS_NOTE));
    note.add_css_class("whelk-prose");
    note.set_wrap(true);
    note.set_xalign(0.0);
    column.append(&note);
    column
}

/// One connector. With a session, a switch turns it on for that session;
/// without one the row says what the server offers and nothing more.
fn connector_row(
    base: &str,
    token: Option<String>,
    member: Option<String>,
    session_id: Option<&str>,
    connector: &whelk_server_client::Connector,
    asked_for_by_preset: bool,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    row.add_css_class("whelk-row");

    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name = gtk4::Label::new(Some(&connector.display_name));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    top.append(&name);

    if connector.badged {
        let badge = gtk4::Label::new(Some("Leaves your network"));
        badge.add_css_class("whelk-meta");
        top.append(&badge);
    }

    let switch = session_id.map(|_| {
        let switch = gtk4::Switch::new();
        switch.set_active(connector.enabled);
        switch.set_valign(gtk4::Align::Center);
        top.append(&switch);
        switch
    });
    row.append(&top);

    if let Some(text) = connector_reach_label(connector) {
        let reach = gtk4::Label::new(Some(&text));
        reach.add_css_class("whelk-meta");
        reach.set_wrap(true);
        reach.set_xalign(0.0);
        row.append(&reach);
    }

    let mut preset_note: Option<gtk4::Label> = None;
    if asked_for_by_preset {
        let note = gtk4::Label::new(Some(if connector.badged {
            "This conversation's preset asked for this. It reaches an external service, so it was \
             left off for you to turn on."
        } else {
            "This conversation's preset asked for this, and turning it on did not take. Turn it \
             on here."
        }));
        note.add_css_class("whelk-prose");
        note.set_wrap(true);
        note.set_xalign(0.0);
        row.append(&note);
        preset_note = Some(note);
    }

    let detail = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    if let Some(text) = connector_reach(connector) {
        let reach = gtk4::Label::new(Some(&text));
        reach.add_css_class("whelk-prose");
        reach.set_wrap(true);
        reach.set_xalign(0.0);
        detail.append(&reach);
    }

    let state = gtk4::Label::new(Some(&whelk_server_client::auth_sentence(&connector.auth)));
    state.add_css_class("whelk-meta");
    state.set_wrap(true);
    state.set_xalign(0.0);
    detail.append(&state);

    if matches!(connector.auth.as_str(), "needs_auth" | "error") {
        let sign_in = gtk4::Button::with_label("Sign in on the server");
        sign_in.set_halign(gtk4::Align::Start);
        {
            let (base, id, state, token, member) = (
                base.to_string(),
                connector.id.clone(),
                state.clone(),
                token.clone(),
                member.clone(),
            );
            sign_in.connect_clicked(move |_| {
                let Ok(url) =
                    whelk_server_client::auth_url(&base, token.as_deref(), member.as_deref(), &id)
                else {
                    state.set_text(
                        "The server could not be asked where to sign in. Is it still reachable?",
                    );
                    return;
                };
                crate::host_launch::open_uri(&url);
            });
        }
        detail.append(&sign_in);
    }

    if let Some(access) = &connector.access {
        detail.append(&access_choice(
            base,
            token.clone(),
            member.clone(),
            &connector.id,
            access,
            &state,
        ));
    }

    let expander = gtk4::Expander::new(Some("Details"));
    expander.set_child(Some(&detail));
    row.append(&expander);

    if let (Some(switch), Some(session_id)) = (switch, session_id) {
        let (base, session_id, id) = (
            base.to_string(),
            session_id.to_string(),
            connector.id.clone(),
        );
        let state = state.clone();
        let reverting = Rc::new(std::cell::Cell::new(false));
        switch.connect_state_set(move |switch, wanted| {
            if reverting.get() {
                return gtk4::glib::Propagation::Proceed;
            }
            let (base, session_id, id, token, member) = (
                base.clone(),
                session_id.clone(),
                id.clone(),
                token.clone(),
                member.clone(),
            );
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(whelk_server_client::set_connector(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &session_id,
                    &id,
                    wanted,
                ));
            });
            let (switch, state, reverting) = (switch.clone(), state.clone(), reverting.clone());
            let preset_note = preset_note.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
                let Ok(answer) = receiver.try_recv() else {
                    return gtk4::glib::ControlFlow::Continue;
                };
                if let Err(end) = answer {
                    reverting.set(true);
                    switch.set_active(!wanted);
                    reverting.set(false);
                    state.set_text(&whelk_server_client::sentence_for_end(&end));
                    state.add_css_class("whelk-failure");
                }
                if let Some(note) = &preset_note {
                    note.set_visible(!switch.is_active());
                }
                gtk4::glib::ControlFlow::Break
            });
            gtk4::glib::Propagation::Proceed
        });
    }
    row
}

fn offer_mentions(
    app: &Rc<App>,
    conversation_id: Option<String>,
    entry: &crate::composer::Composer,
    popover: &gtk4::Popover,
    list: &gtk4::ListBox,
    note: &gtk4::Label,
    asked: &Rc<RefCell<String>>,
) {
    let text = entry.text().to_string();
    let caret_chars = entry.position();
    let caret = if caret_chars < 0 {
        text.len()
    } else {
        text.char_indices()
            .nth(caret_chars as usize)
            .map(|(offset, _)| offset)
            .unwrap_or(text.len())
    };
    let Some(mention) = whelk_core::mention::mention_being_typed(text, caret as u32) else {
        popover.popdown();
        asked.borrow_mut().clear();
        return;
    };
    let grants = app.store.borrow().mention_grants().unwrap_or_default();
    let names: Vec<String> = grants.iter().map(|grant| grant.name.clone()).collect();
    if let Some(named) =
        whelk_core::mention::mention_grant_named(mention.target.clone(), names.clone())
    {
        if let Some(grant) = grants.iter().find(|grant| grant.name == named) {
            let under = whelk_core::mention::mention_under_grant(mention.target.clone(), named);
            let offered =
                whelk_core::mention::local_candidates(std::path::Path::new(&grant.token), &under);
            let prefixed: Vec<String> = offered
                .names
                .iter()
                .map(|name| format!("{}/{name}", grant.name))
                .collect();
            *asked.borrow_mut() = mention.target.clone();
            fill_picker(list, note, &prefixed, offered.total as u32);
            if prefixed.is_empty() {
                popover.popdown();
            } else {
                popover.popup();
            }
            return;
        }
    }
    let armed = conversation_id.and_then(|id| {
        app.armed.borrow().get(&id).map(|it| {
            (
                it.base_url.clone(),
                it.token.clone(),
                it.member.clone(),
                it.session_id.clone(),
            )
        })
    });
    let Some((base, token, member, session_id)) = armed else {
        let offered: Vec<String> = names
            .iter()
            .filter(|name| {
                mention.target.is_empty()
                    || whelk_core::search::find_ignoring_case(name, &mention.target).is_some()
            })
            .map(|name| format!("{name}/"))
            .collect();
        *asked.borrow_mut() = mention.target.clone();
        fill_picker(list, note, &offered, offered.len() as u32);
        if offered.is_empty() {
            popover.popdown();
        } else {
            popover.popup();
        }
        return;
    };
    if *asked.borrow() == mention.target && popover.is_visible() {
        return;
    }
    *asked.borrow_mut() = mention.target.clone();

    let (sender, receiver) = std::sync::mpsc::channel();
    let target = mention.target.clone();
    std::thread::spawn(move || {
        let answer = whelk_server_client::mention_candidates(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session_id,
            &target,
        );
        let _ = sender.send((target, answer));
    });

    let (popover, list, note, asked) = (popover.clone(), list.clone(), note.clone(), asked.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let (target, answer) = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break;
            }
        };
        if *asked.borrow() != target {
            return gtk4::glib::ControlFlow::Break;
        }
        let Ok((candidates, total)) = answer else {
            popover.popdown();
            return gtk4::glib::ControlFlow::Break;
        };
        fill_picker(&list, &note, &candidates, total);
        if candidates.is_empty() {
            popover.popdown();
        } else {
            popover.popup();
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn fill_picker(list: &gtk4::ListBox, note: &gtk4::Label, candidates: &[String], total: u32) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    for candidate in candidates {
        let label = gtk4::Label::new(Some(candidate));
        label.set_xalign(0.0);
        label.add_css_class("whelk-mono");
        label.set_margin_top(4);
        label.set_margin_bottom(4);
        label.set_margin_start(8);
        label.set_margin_end(8);
        list.append(&label);
    }
    if total as usize > candidates.len() {
        note.set_text(&format!(
            "showing {} of {} matches",
            candidates.len(),
            total
        ));
        note.set_visible(true);
    } else {
        note.set_visible(false);
    }
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
    }
}

fn move_picker(list: &gtk4::ListBox, by: i32) {
    let current = list.selected_row().map(|row| row.index()).unwrap_or(0);
    let wanted = (current + by).max(0);
    if let Some(row) = list.row_at_index(wanted) {
        if row.is_selectable() && row.is_sensitive() {
            list.select_row(Some(&row));
        }
    }
}

fn choose_mention(
    entry: &crate::composer::Composer,
    popover: &gtk4::Popover,
    list: &gtk4::ListBox,
) {
    let Some(row) = list.selected_row() else {
        return;
    };
    let Some(label) = row
        .child()
        .and_then(|child| child.downcast::<gtk4::Label>().ok())
    else {
        return;
    };
    let chosen = label.text().to_string();
    let text = entry.text().to_string();
    let caret_chars = entry.position();
    let caret = if caret_chars < 0 {
        text.len()
    } else {
        text.char_indices()
            .nth(caret_chars as usize)
            .map(|(offset, _)| offset)
            .unwrap_or(text.len())
    };
    let Some(mention) = whelk_core::mention::mention_being_typed(text.clone(), caret as u32) else {
        popover.popdown();
        return;
    };
    let edit = whelk_core::mention::apply_mention(text, mention, chosen);
    entry.set_text(&edit.text);
    let caret_chars = edit.text[..edit.caret as usize].chars().count() as i32;
    entry.set_position(caret_chars);
    popover.popdown();
}

#[derive(Clone)]
pub struct ArmedSession {
    pub base_url: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub session_id: String,
    pub generation: u64,
}

fn abort_agent_turn(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str) {
    let Some((base, token, member, session)) =
        app.armed.borrow().get(conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        return;
    };
    present_notice_in(transcript, "Stopping the turn\u{2026}");
    let transcript = transcript.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::abort_turn(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session,
        ));
    });
    let mut answer = woken(receiver);
    gtk4::glib::spawn_future_local(async move {
        if let Some(Err(end)) = answer.recv().await {
            present_failure_in(&transcript, &whelk_server_client::sentence_for_end(&end));
        }
    });
}

fn show_committed_answer(committed: &gtk4::Box, option: &whelk_core::event::PermissionOption) {
    while let Some(child) = committed.first_child() {
        committed.remove(&child);
    }
    let denied = option.kind == whelk_core::event::PermissionOptionKind::Deny;
    let mark = gtk4::Label::new(Some(if denied { "\u{2715}" } else { "\u{2713}" }));
    mark.add_css_class(if denied {
        "whelk-failure"
    } else {
        "whelk-success"
    });
    committed.append(&mark);
    let label = gtk4::Label::new(Some(&option.label));
    label.add_css_class("whelk-prose");
    label.set_xalign(0.0);
    label.set_wrap(true);
    committed.append(&label);
    let spinner = gtk4::Spinner::new();
    spinner.start();
    committed.append(&spinner);
}

#[derive(Clone)]
struct PermissionControls {
    card: gtk4::Box,
    buttons: gtk4::Box,
    committed: gtk4::Box,
}

fn restore_permission_options(
    controls: &PermissionControls,
    answer: &Rc<RefCell<crate::permission_answer::PermissionAnswer>>,
) {
    answer.borrow_mut().restore();
    while let Some(child) = controls.committed.first_child() {
        controls.committed.remove(&child);
    }
    controls.committed.set_visible(false);
    controls.buttons.set_visible(true);
}

fn answer_permission(
    app: &Rc<App>,
    conversation_id: &str,
    controls: &PermissionControls,
    answer: &Rc<RefCell<crate::permission_answer::PermissionAnswer>>,
    request_id: &str,
    option_id: &str,
) {
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        restore_permission_options(controls, answer);
        present_failure_in(
            &controls.card,
            "This chat is not attached to its session, so the answer could not be sent. Add a workspace again.",
        );
        return;
    };
    let (request_id, option_id) = (request_id.to_string(), option_id.to_string());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::answer_permission(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session_id,
            &request_id,
            &option_id,
        ));
    });
    let (controls, answer) = (controls.clone(), answer.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                restore_permission_options(&controls, &answer);
                return gtk4::glib::ControlFlow::Break;
            }
        };
        if let Err(end) = result {
            if !end.likely_applied() {
                restore_permission_options(&controls, &answer);
                present_failure_in(&controls.card, &whelk_server_client::sentence_for_end(&end));
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

/// The answer path a notification button takes: no card to make insensitive,
/// so a refusal is written to the transcript instead.
fn send_permission_answer(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    request_id: &str,
    option_id: &str,
) {
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        present_failure_in(
            transcript,
            "This chat is not attached to its session, so the answer could not be sent. Add a workspace again.",
        );
        return;
    };
    let (request_id, option_id) = (request_id.to_string(), option_id.to_string());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::answer_permission(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session_id,
            &request_id,
            &option_id,
        ));
    });
    let transcript = transcript.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break
            }
        };
        if let Err(end) = answer {
            if !end.likely_applied() {
                present_failure_in(&transcript, &whelk_server_client::sentence_for_end(&end));
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn permission_card(
    app: &Rc<App>,
    conversation_id: &str,
    request: &whelk_core::event::PermissionRequest,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-code");

    let title = gtk4::Label::new(Some(&request.title));
    title.add_css_class("whelk-prose");
    title.set_xalign(0.0);
    title.set_wrap(true);
    card.append(&title);

    if let Some(label) = request.reversibility.and_then(|class| class.label()) {
        let badge = gtk4::Label::new(Some(label));
        badge.add_css_class("whelk-secondary");
        badge.set_xalign(0.0);
        card.append(&badge);
    }

    if let Some(anchor) = &request.anchor {
        let summary = gtk4::Label::new(Some(&anchor.summary));
        summary.add_css_class("whelk-prose");
        summary.set_xalign(0.0);
        summary.set_wrap(true);
        card.append(&summary);
        for item in &anchor.fields {
            let line = gtk4::Label::new(Some(&format!("{}: {}", item.label, item.value)));
            line.add_css_class("whelk-secondary");
            line.set_xalign(0.0);
            line.set_wrap(true);
            card.append(&line);
        }
        if let Some(body) = &anchor.body {
            let text = gtk4::Label::new(Some(body));
            text.add_css_class("whelk-mono");
            text.set_xalign(0.0);
            text.set_wrap(true);
            text.set_selectable(true);
            card.append(&text);
        }
    }

    if let Some(detail) = &request.detail {
        if whelk_core::diff::looks_like_diff(detail.clone()) {
            card.append(&patch_view(detail));
        } else {
            let label = gtk4::Label::new(Some(detail));
            label.add_css_class("whelk-mono");
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_selectable(true);
            card.append(&label);
        }
    }

    if let Some(patterns) = &request.patterns {
        for pattern in patterns {
            let label = gtk4::Label::new(Some(pattern));
            label.add_css_class("whelk-mono");
            label.add_css_class("whelk-meta");
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            card.append(&label);
        }
    }

    if let Some(directory) = &request.working_directory {
        let label = gtk4::Label::new(Some(&format!("in {directory}")));
        label.add_css_class("whelk-mono");
        label.set_xalign(0.0);
        label.set_wrap(true);
        card.append(&label);
    }

    if let Some(agent) = &request.agent {
        let label = gtk4::Label::new(Some(&format!("asked by {agent}")));
        label.add_css_class("whelk-meta");
        label.set_xalign(0.0);
        card.append(&label);
    }

    let conversation_id = conversation_id.to_string();
    if let Some(host) = app
        .armed
        .borrow()
        .get(&conversation_id)
        .map(|armed| armed.base_url.clone())
    {
        let label = gtk4::Label::new(Some(&format!("on {host}")));
        label.add_css_class("whelk-meta");
        label.set_xalign(0.0);
        card.append(&label);
    }

    if let Some(scope) = &request.always_scope {
        if !scope.is_empty() {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let lead = gtk4::Label::new(Some("Allowing for this session covers"));
            lead.add_css_class("whelk-prose");
            lead.set_xalign(0.0);
            row.append(&lead);
            let names = gtk4::Label::new(Some(&scope.join(", ")));
            names.add_css_class("whelk-mono");
            names.set_xalign(0.0);
            names.set_wrap(true);
            names.set_hexpand(true);
            row.append(&names);
            card.append(&row);
        }
    }

    let committed = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    committed.set_visible(false);
    let answer = Rc::new(RefCell::new(
        crate::permission_answer::PermissionAnswer::new(),
    ));
    let buttons = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let controls = PermissionControls {
        card: card.clone(),
        buttons: buttons.clone(),
        committed: committed.clone(),
    };
    let primary_id = request
        .options
        .iter()
        .find(|option| option.kind == whelk_core::event::PermissionOptionKind::Allow)
        .map(|option| option.id.0.clone());
    for option in &request.options {
        let button = gtk4::Button::with_label(&option.label);
        button.set_hexpand(true);
        if Some(&option.id.0) == primary_id.as_ref() {
            button.add_css_class("whelk-preferred");
        }
        if option.kind == whelk_core::event::PermissionOptionKind::Deny {
            button.add_css_class("whelk-danger");
        }
        let (app, request_id, option_id) = (
            app.clone(),
            request.request_id.0.clone(),
            option.id.0.clone(),
        );
        let option = option.clone();
        let conversation_id = conversation_id.clone();
        let (controls_for_click, answer_for_click) = (controls.clone(), answer.clone());
        button.connect_clicked(move |_| {
            if !answer_for_click.borrow_mut().commit(option.clone()) {
                return;
            }
            show_committed_answer(&controls_for_click.committed, &option);
            controls_for_click.buttons.set_visible(false);
            controls_for_click.committed.set_visible(true);
            answer_permission(
                &app,
                &conversation_id,
                &controls_for_click,
                &answer_for_click,
                &request_id,
                &option_id,
            )
        });
        buttons.append(&button);
    }
    card.append(&buttons);
    card.append(&committed);
    card
}

fn child_sessions_view(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    children: &[whelk_core::projection::ChildSessionView],
) -> gtk4::Box {
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let label = gtk4::Label::new(Some("CHILD SESSIONS"));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    list.append(&label);
    for child in children {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let status = gtk4::Label::new(Some(child_status_word(child)));
        status.add_css_class("whelk-label");
        if child_is_waiting(child) {
            status.add_css_class("whelk-accent-glyph");
        }
        status.set_valign(gtk4::Align::Start);
        row.append(&status);
        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        text.set_hexpand(true);
        let prompt = gtk4::Label::new(Some(child.prompt.trim()));
        prompt.set_xalign(0.0);
        prompt.set_wrap(true);
        prompt.set_lines(2);
        prompt.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        text.append(&prompt);
        if let Some(answer) = child.answer.as_deref().filter(|a| !a.trim().is_empty()) {
            let said = gtk4::Label::new(Some(answer.trim()));
            said.set_xalign(0.0);
            said.set_wrap(true);
            said.set_lines(3);
            said.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            text.append(&said);
        }
        row.append(&text);
        let open = gtk4::Button::with_label("Open");
        open.set_valign(gtk4::Align::Start);
        open.set_tooltip_text(Some("Open the transcript of this child session."));
        {
            let (app, transcript, session_id) =
                (app.clone(), transcript.clone(), child.session_id.clone());
            open.connect_clicked(move |_| open_child_session(&app, &transcript, &session_id));
        }
        row.append(&open);
        list.append(&row);
    }
    list
}

fn child_is_waiting(child: &whelk_core::projection::ChildSessionView) -> bool {
    child.status.is_none() && child.waiting
}

fn child_status_word(child: &whelk_core::projection::ChildSessionView) -> &'static str {
    if child_is_waiting(child) {
        return "waiting for you";
    }
    match child.status {
        None => "working",
        Some(whelk_core::event::ToolCallStatus::Completed) => "done",
        Some(whelk_core::event::ToolCallStatus::Failed) => "failed",
        Some(whelk_core::event::ToolCallStatus::Cancelled) => "cancelled",
        Some(whelk_core::event::ToolCallStatus::Unknown) => "stopped",
    }
}

fn open_child_session(app: &Rc<App>, transcript: &gtk4::Box, session_id: &str) {
    let Some(parent) = app.selected.borrow().clone() else {
        return;
    };
    let opened = {
        let mut store = app.store.borrow_mut();
        let parent_row = store
            .armed_conversations()
            .ok()
            .and_then(|rows| rows.into_iter().find(|row| row.conversation_id == parent));
        let model = store
            .conversation_by_id(&parent)
            .ok()
            .flatten()
            .and_then(|it| it.model_id);
        let server_id = store
            .conversation_by_id(&parent)
            .ok()
            .flatten()
            .and_then(|it| it.server_id);
        match parent_row {
            Some(row) => store
                .attach_session(
                    session_id,
                    row.host.as_deref().unwrap_or_default(),
                    row.harness
                        .as_deref()
                        .unwrap_or(crate::setup::KIND_WHELK_HUB),
                    row.workspace.as_deref().unwrap_or_default(),
                    model.as_deref(),
                    server_id.as_deref(),
                    now_ms(),
                )
                .map(|(id, _)| id)
                .map_err(|error| error.to_string()),
            None => Err("This chat has no server session, so its child session cannot be opened. Add a workspace again, then try.".to_string()),
        }
    };
    match opened {
        Ok(conversation_id) => {
            *app.selected.borrow_mut() = Some(conversation_id.clone());
            reattach(app, transcript, &conversation_id);
            if let Some(sidebar) = app.sidebar.borrow().clone() {
                reload_sidebar(app, &sidebar);
            }
            render_transcript(app, transcript);
        }
        Err(why) => present_failure_in(transcript, &why),
    }
}

fn tool_call_row(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    call: &whelk_core::projection::ToolCallView,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    card.add_css_class("whelk-code");

    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let name = gtk4::Label::new(Some(&call.name));
    name.add_css_class("whelk-mono");
    name.set_xalign(0.0);
    title.append(&name);
    if let Some(summary) =
        whelk_core::tool_summary::describe_tool_args(&call.name, &call.arguments).summary
    {
        let label = gtk4::Label::new(Some(summary.as_str()));
        label.add_css_class("whelk-mono");
        label.add_css_class("whelk-meta");
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title.append(&label);
    }
    heading.append(&title);
    if let Some(source) = call.source.as_ref().filter(|source| source.badged) {
        let badge = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        badge.add_css_class("whelk-badge");
        badge.set_valign(gtk4::Align::Center);
        badge.set_tooltip_text(Some("This call left your network."));
        let glyph = gtk4::Image::from_icon_name("weather-overcast-symbolic");
        glyph.add_css_class("whelk-badge-label");
        badge.append(&glyph);
        let name = gtk4::Label::new(Some(&source.connector_id));
        name.add_css_class("whelk-badge-label");
        badge.append(&name);
        let tier = match source.tier.as_deref() {
            Some("unsigned") => Some("Unsigned"),
            Some("community") => Some("Community"),
            Some("verified") => Some("Verified"),
            _ => None,
        };
        if let Some(tier) = tier {
            let tier_label = gtk4::Label::new(Some(tier));
            tier_label.add_css_class("whelk-meta");
            badge.append(&tier_label);
        }
        let spoken = match tier {
            Some(tier) => format!("{} \u{b7} {tier}", source.connector_id),
            None => source.connector_id.clone(),
        };
        badge.update_property(&[gtk4::accessible::Property::Label(&spoken)]);
        heading.append(&badge);
    }

    let (status_text, status_color) = match &call.status {
        Some(whelk_core::event::ToolCallStatus::Completed) => ("done", Some("whelk-success")),
        Some(whelk_core::event::ToolCallStatus::Failed) => ("failed", Some("whelk-failure")),
        Some(whelk_core::event::ToolCallStatus::Cancelled) => ("cancelled", None),
        Some(whelk_core::event::ToolCallStatus::Unknown) => ("stopped", None),
        None => ("calling\u{2026}", None),
    };
    let status = gtk4::Label::new(Some(status_text));
    status.add_css_class("whelk-label");
    if let Some(color) = status_color {
        status.add_css_class(color);
    }
    heading.append(&status);
    card.append(&heading);

    if !call.arguments.trim().is_empty() {
        let arguments = gtk4::Label::new(Some(call.arguments.trim()));
        arguments.add_css_class("whelk-mono");
        arguments.set_xalign(0.0);
        arguments.set_wrap(true);
        arguments.set_lines(4);
        arguments.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        card.append(&arguments);
    }

    if !call.live_output.is_empty() {
        let live = gtk4::Label::new(Some(&whelk_core::projection::live_output_tail(
            call.live_output.clone(),
            whelk_core::projection::LIVE_OUTPUT_SHOWN_LINES,
        )));
        live.add_css_class("whelk-mono");
        live.add_css_class("whelk-meta");
        live.set_xalign(0.0);
        live.set_selectable(true);
        card.append(&live);
    }

    if !call.children.is_empty() {
        card.append(&child_sessions_view(app, transcript, &call.children));
    }

    let answer = call
        .result
        .clone()
        .and_then(|result| whelk_core::brain::brain_answer(call.name.clone(), result));
    if let Some(answer) = answer {
        card.append(&brain_facts_view(
            &answer.facts,
            &answer.entities,
            false,
            answer.abstained,
            answer.reason.as_deref(),
        ));
        return card;
    }
    let has_output = !call.parts.is_empty() || call.result.is_some();
    if has_output {
        let output = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        if call.parts.is_empty() {
            if let Some(result) = &call.result {
                let label = gtk4::Label::new(Some(result.trim()));
                label.add_css_class("whelk-mono");
                label.set_xalign(0.0);
                label.set_wrap(true);
                label.set_selectable(true);
                output.append(&label);
            }
        } else {
            for part in &call.parts {
                output.append(&tool_part_view(part));
            }
        }
        let expander = gtk4::Expander::new(Some("Result"));
        expander.set_child(Some(&output));
        expander.set_expanded(crate::tool_layout::opens_with_its_diff(&call.parts));
        card.append(&expander);
    }
    for (text, class) in call
        .model_view
        .iter()
        .flat_map(crate::tool_layout::model_view_lines)
    {
        let label = gtk4::Label::new(Some(&text));
        label.add_css_class(class);
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_selectable(true);
        card.append(&label);
    }
    card
}

fn brain_view_lines(
    facts: &[whelk_core::brain::BrainFact],
    entities: &[whelk_core::brain::BrainEntity],
    cited: bool,
    abstained: bool,
    reason: Option<&str>,
) -> Vec<(String, &'static [&'static str])> {
    const META: &[&str] = &["whelk-meta"];
    const PROSE: &[&str] = &["whelk-prose"];
    const SOURCE: &[&str] = &["whelk-mono", "whelk-meta"];
    let badge = if cited {
        "Cited from the org brain, on your server"
    } else {
        "Org brain, on your server"
    };
    let mut lines = vec![(badge.to_string(), META)];
    if abstained {
        lines.push((
            whelk_core::brain::brain_abstain_line(reason.map(str::to_string)),
            PROSE,
        ));
        return lines;
    }
    for entity in entities {
        let text = entity
            .summary
            .as_ref()
            .map_or(entity.name.clone(), |summary| {
                format!("{}: {summary}", entity.name)
            });
        lines.push((text, PROSE));
    }
    for fact in facts {
        lines.push((fact.text.clone(), PROSE));
        let validity =
            whelk_core::brain::fact_validity(fact.valid_at.clone(), fact.invalid_at.clone());
        lines.push((validity.label, SOURCE));
        for source in &fact.sources {
            lines.push((whelk_core::brain::brain_source_line(source.clone()), SOURCE));
        }
    }
    lines
}

fn brain_facts_view(
    facts: &[whelk_core::brain::BrainFact],
    entities: &[whelk_core::brain::BrainEntity],
    cited: bool,
    abstained: bool,
    reason: Option<&str>,
) -> gtk4::Box {
    let view = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    view.add_css_class("whelk-code");
    for (text, classes) in brain_view_lines(facts, entities, cited, abstained, reason) {
        let label = gtk4::Label::new(Some(&text));
        for class in classes {
            label.add_css_class(class);
        }
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_selectable(true);
        view.append(&label);
    }
    view
}

fn take_attachment(app: &Rc<App>, conversation_id: Option<&str>, path: &std::path::Path) {
    let Some(conversation_id) = conversation_id else {
        return;
    };
    if let Ok(Ok(attachment)) = whelk_record::attachment::Attachment::from_path(path) {
        app.pending
            .borrow_mut()
            .entry(conversation_id.to_string())
            .or_default()
            .push(attachment);
    }
}

fn redraw_chips(app: &Rc<App>, conversation_id: Option<&str>, chips: &gtk4::Box) {
    while let Some(child) = chips.first_child() {
        chips.remove(&child);
    }
    let all = app.pending.borrow();
    let pending = conversation_id
        .and_then(|id| all.get(id))
        .map(Vec::as_slice)
        .unwrap_or_default();
    chips.set_visible(!pending.is_empty());
    for (index, attachment) in pending.iter().enumerate() {
        let chip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chip.add_css_class("whelk-row");

        let name = gtk4::Label::new(Some(
            attachment
                .filename
                .as_deref()
                .unwrap_or(attachment.kind.wire()),
        ));
        name.add_css_class("whelk-mono");
        chip.append(&name);

        if let Some(note) = attachment.note() {
            let label = gtk4::Label::new(Some(note));
            label.add_css_class("whelk-label");
            chip.append(&label);
        }

        let remove = gtk4::Button::with_label("×");
        remove.set_tooltip_text(Some("Remove"));
        {
            let (app, chips) = (app.clone(), chips.clone());
            let conversation_id = conversation_id.map(str::to_string);
            remove.connect_clicked(move |_| {
                if let Some(id) = conversation_id.as_deref() {
                    if let Some(pending) = app.pending.borrow_mut().get_mut(id) {
                        if index < pending.len() {
                            pending.remove(index);
                        }
                    }
                }
                redraw_chips(&app, conversation_id.as_deref(), &chips);
            });
        }
        chip.append(&remove);
        chips.append(&chip);
    }
}

fn clear_waiting(transcript: &gtk4::Box) {
    let mut child = transcript.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
            if label.has_css_class("whelk-notice")
                && whelk_server_client::chat::is_waiting_sentence(&label.text())
            {
                transcript.remove(label);
            }
        }
    }
}

fn notice_label(sentence: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(sentence));
    label.add_css_class("whelk-notice");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

pub(crate) fn present_notice_in(transcript: &gtk4::Box, sentence: &str) {
    transcript.append(&notice_label(sentence));
}

/// The action a notice offers, so a notice that names a fix is not a dead end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NoticeAction {
    AddServer,
    OpenSettings,
}

impl NoticeAction {
    fn marker_class(self) -> &'static str {
        match self {
            NoticeAction::AddServer => "whelk-notice-add-server",
            NoticeAction::OpenSettings => "whelk-notice-open-settings",
        }
    }

    fn from_label(label: &gtk4::Label) -> Option<Self> {
        if label.has_css_class("whelk-notice-add-server") {
            Some(NoticeAction::AddServer)
        } else if label.has_css_class("whelk-notice-open-settings") {
            Some(NoticeAction::OpenSettings)
        } else {
            None
        }
    }

    fn label_text(self) -> &'static str {
        match self {
            NoticeAction::AddServer => "Add a Whelk Server",
            NoticeAction::OpenSettings => "Open Settings",
        }
    }
}

/// A notice with a control that clears the block it names. The action marker
/// rides on the label's css class, so `notices_in` recovers it across a redraw.
pub(crate) fn present_notice_action_in(
    transcript: &gtk4::Box,
    sentence: &str,
    action: NoticeAction,
    app: &Rc<App>,
) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-notice-row");
    let label = notice_label(sentence);
    label.add_css_class(action.marker_class());
    label.set_hexpand(true);
    row.append(&label);
    let button = gtk4::Button::with_label(action.label_text());
    button.add_css_class("whelk-send");
    {
        let app = app.clone();
        button.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else {
                return;
            };
            match action {
                NoticeAction::AddServer => {
                    crate::add_server_view::present_with(&app, &window, None)
                }
                NoticeAction::OpenSettings => crate::settings_view::present(&app, &window),
            }
        });
    }
    row.append(&button);
    transcript.append(&row);
}

/// The notices drawn into a transcript box, so a redraw can put them back. The
/// third field is the action an action-carrying notice offers.
fn notices_in(transcript: &gtk4::Box) -> Vec<(String, bool, Option<NoticeAction>)> {
    let mut found = Vec::new();
    let mut child = transcript.first_child();
    while let Some(widget) = child {
        if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
            if label.has_css_class("whelk-failure") {
                found.push((label.text().to_string(), true, None));
            } else if label.has_css_class("whelk-notice") {
                found.push((
                    label.text().to_string(),
                    false,
                    NoticeAction::from_label(label),
                ));
            }
        } else if widget.has_css_class("whelk-notice-row") {
            if let Some(label) = widget
                .downcast_ref::<gtk4::Box>()
                .and_then(|row| row.first_child())
                .and_downcast::<gtk4::Label>()
            {
                found.push((
                    label.text().to_string(),
                    false,
                    NoticeAction::from_label(&label),
                ));
            }
        }
        child = widget.next_sibling();
    }
    found
}

/// Drops the notices a transcript box holds: a new message is a fresh start
/// for "the last one did not send".
fn dismiss_notices_in(transcript: &gtk4::Box) {
    let mut child = transcript.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        let is_notice = widget.downcast_ref::<gtk4::Label>().is_some_and(|label| {
            label.has_css_class("whelk-failure") || label.has_css_class("whelk-notice")
        }) || widget.has_css_class("whelk-notice-row");
        if is_notice {
            transcript.remove(&widget);
        }
    }
}

fn present_failure_in(transcript: &gtk4::Box, sentence: &str) {
    let label = gtk4::Label::new(Some(sentence));
    label.add_css_class("whelk-failure");
    label.set_wrap(true);
    label.set_xalign(0.0);
    transcript.append(&label);
}

pub fn grouped_rows(
    conversations: Vec<crate::store::Conversation>,
    now_millis: i64,
    utc_offset_seconds: i32,
) -> Vec<(Option<String>, Vec<crate::store::Conversation>)> {
    let (pinned, dated): (Vec<_>, Vec<_>) = conversations.into_iter().partition(|row| row.pinned);

    let mut groups: Vec<(Option<String>, Vec<crate::store::Conversation>)> = Vec::new();
    if !pinned.is_empty() {
        groups.push((Some("Pinned".to_string()), pinned));
    }

    let mut buckets: Vec<(i64, String, Vec<crate::store::Conversation>)> = Vec::new();
    for conversation in dated {
        let bucket = whelk_core::conversation_grouping::day_bucket(
            conversation.updated_at,
            now_millis,
            utc_offset_seconds,
        );
        let rank = bucket.rank();
        let title = bucket_label(bucket, now_millis, utc_offset_seconds);
        match buckets.iter_mut().find(|(known, _, _)| *known == rank) {
            Some((_, _, rows)) => rows.push(conversation),
            None => buckets.push((rank, title, vec![conversation])),
        }
    }
    buckets.sort_by_key(|(rank, _, _)| *rank);
    groups.extend(
        buckets
            .into_iter()
            .map(|(_, title, rows)| (Some(title), rows)),
    );
    groups
}

fn bucket_label(
    bucket: whelk_core::conversation_grouping::DayBucket,
    now_millis: i64,
    utc_offset_seconds: i32,
) -> String {
    use whelk_core::conversation_grouping::DayBucket;
    match bucket {
        DayBucket::Today => "Today".to_string(),
        DayBucket::Yesterday => "Yesterday".to_string(),
        DayBucket::PreviousSevenDays => "Previous 7 Days".to_string(),
        DayBucket::PreviousThirtyDays => "Previous 30 Days".to_string(),
        DayBucket::Month { year, month } => {
            let this_year = whelk_core::conversation_grouping::day_bucket(
                now_millis,
                now_millis,
                utc_offset_seconds,
            );
            let _ = this_year;
            let now = gtk4::glib::DateTime::from_unix_local(now_millis / 1000).ok();
            let now_year = now.as_ref().map(|when| when.year()).unwrap_or(year);
            let when = gtk4::glib::DateTime::from_local(year, month as i32, 1, 0, 0, 0.0).ok();
            match when {
                Some(when) => {
                    let format = if year == now_year { "%B" } else { "%B %Y" };
                    when.format(format)
                        .map(|formatted| formatted.to_string())
                        .unwrap_or_else(|_| format!("{year}-{month:02}"))
                }
                None => format!("{year}-{month:02}"),
            }
        }
    }
}

fn conversation_masthead(count: usize) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_activatable(false);
    row.set_selectable(false);
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    line.set_margin_top(6);
    line.set_margin_start(8);
    line.set_margin_bottom(2);
    let title = gtk4::Label::new(Some("Chats"));
    title.add_css_class("whelk-masthead");
    title.set_xalign(0.0);
    line.append(&title);
    let count_label = gtk4::Label::new(Some(&count.to_string()));
    count_label.add_css_class("whelk-label");
    count_label.set_valign(gtk4::Align::End);
    count_label.set_margin_bottom(3);
    line.append(&count_label);
    row.set_child(Some(&line));
    row
}

fn list_heading(text: &str) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_activatable(false);
    row.set_selectable(false);
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    // Tighter section gap, matching the Apple and Android list density (WHK-1652).
    label.set_margin_top(8);
    label.set_margin_start(8);
    row.set_child(Some(&label));
    row
}

fn attach_row_menu(row: &gtk4::ListBoxRow, conversation_id: &str, pinned: bool) {
    let menu = gtk4::gio::Menu::new();
    for (label, action) in [
        ("Open beside", "row.beside"),
        (if pinned { "Unpin" } else { "Pin" }, "row.pin"),
        ("Rename", "row.rename"),
        ("Delete", "row.delete"),
    ] {
        let item = gtk4::gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(action), Some(&conversation_id.to_variant()));
        menu.append_item(&item);
    }

    let popover = gtk4::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(row);
    popover.set_has_arrow(false);

    let click = gtk4::GestureClick::new();
    click.set_button(3);
    {
        let popover = popover.clone();
        click.connect_pressed(move |_, _, x, y| {
            popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        });
    }
    row.add_controller(click);

    unsafe { row.set_data("whelk-id", conversation_id.to_string()) };
    unsafe { row.set_data("whelk-menu", popover) };
}

fn clear_rows(sidebar: &gtk4::ListBox) {
    while let Some(child) = sidebar.first_child() {
        unparent_menu(&child);
        sidebar.remove(&child);
    }
}

fn unparent_menu(child: &gtk4::Widget) {
    if let Some(menu) = unsafe { child.data::<gtk4::PopoverMenu>("whelk-menu") } {
        unsafe { menu.as_ref().unparent() };
    }
    if let Some(card) = unsafe { child.data::<gtk4::Popover>("whelk-waiting-card") } {
        unsafe { card.as_ref().unparent() };
    }
}

fn note_parked(
    app: &Rc<App>,
    conversation_id: &str,
    request: Option<&whelk_core::event::PermissionRequest>,
) {
    let now = request.map(|request| request.request_id.0.clone());
    let before = match &now {
        Some(id) => app
            .parked
            .borrow_mut()
            .insert(conversation_id.to_string(), id.clone()),
        None => app.parked.borrow_mut().remove(conversation_id),
    };
    if before == now {
        return;
    }
    if let Some(sidebar) = app.sidebar.borrow().clone() {
        reload_sidebar(app, &sidebar);
    }
}

fn waiting_section(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    let Ok(logs) = app.store.borrow().waiting_logs() else {
        return;
    };
    let fold = whelk_core::waiting::fold_waiting(logs);
    if fold.items.is_empty() && fold.unreadable.is_empty() {
        return;
    }
    sidebar.append(&list_heading("Waiting for you"));
    if !fold.unreadable.is_empty() {
        let row = gtk4::ListBoxRow::new();
        row.set_activatable(false);
        row.set_selectable(false);
        let label = gtk4::Label::new(Some(&unreadable_sentence(fold.unreadable.len())));
        label.add_css_class("whelk-failure");
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_margin_start(8);
        row.set_child(Some(&label));
        sidebar.append(&row);
    }
    for item in fold.items {
        sidebar.append(&waiting_row(app, &item));
    }
}

fn away_section(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    let away = app.away.borrow();
    let Some(away) = away.as_ref() else {
        return;
    };
    let rows: Vec<(&str, &whelk_server_client::HubAwayItem)> = away
        .finished
        .iter()
        .map(|item| ("Finished", item))
        .chain(away.waiting.iter().map(|item| ("Waiting", item)))
        .chain(away.approvals.iter().map(|item| ("Approval", item)))
        .chain(away.facts.iter().map(|item| ("Fact", item)))
        .collect();
    if rows.is_empty() {
        return;
    }
    sidebar.append(&list_heading("While you were away"));
    for (category, item) in rows {
        sidebar.append(&away_row(app, category, item));
    }
}

fn away_row(
    app: &Rc<App>,
    category: &str,
    item: &whelk_server_client::HubAwayItem,
) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.add_css_class("whelk-row");
    row.set_selectable(false);
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    column.set_margin_start(8);
    let title = gtk4::Label::new(Some(&item.title));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    column.append(&title);
    let detail = if item.detail.is_empty() {
        category.to_string()
    } else {
        format!("{category} \u{b7} {}", item.detail)
    };
    let label = gtk4::Label::new(Some(&detail));
    label.add_css_class("whelk-row-status");
    label.set_xalign(0.0);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    column.append(&label);
    row.set_child(Some(&column));
    let link = item.link.clone();
    if !link.is_empty() && !link.starts_with("[b:") {
        let app = app.clone();
        let click = gtk4::GestureClick::new();
        click.connect_released(move |_, _, _, _| app.open_conversation(&link, false));
        row.add_controller(click);
    }
    row
}

fn away_seen_path() -> std::path::PathBuf {
    crate::overlay::config_path().with_file_name("away-last-seen")
}

fn away_last_seen() -> Option<i64> {
    std::fs::read_to_string(away_seen_path())
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

fn mark_away_seen() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0);
    let _ = std::fs::write(away_seen_path(), now.to_string());
}

fn start_away_fetch(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let member = if server.has_api_key {
        crate::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(app, &server.id, member.clone());
    let base = server.base_url.clone();
    let since = away_last_seen();
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::while_away(
            &base,
            token.as_deref(),
            member.as_deref(),
            since,
        ));
    });
    let app = app.clone();
    let sidebar = sidebar.clone();
    glib::timeout_add_local(
        std::time::Duration::from_millis(60),
        move || match receiver.try_recv() {
            Ok(Ok(away)) => {
                *app.away.borrow_mut() = Some(away);
                mark_away_seen();
                reload_sidebar(&app, &sidebar);
                glib::ControlFlow::Break
            }
            Ok(Err(_)) => glib::ControlFlow::Break,
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        },
    );
}

fn unreadable_sentence(count: usize) -> String {
    if count == 1 {
        "1 session could not be read. Open it to see why.".to_string()
    } else {
        format!("{count} sessions could not be read. Open them to see why.")
    }
}

fn waiting_row(app: &Rc<App>, item: &whelk_core::waiting::Waiting) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.add_css_class("whelk-row");
    row.set_selectable(false);
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    column.set_margin_start(8);
    let session = gtk4::Label::new(Some(&item.session_title));
    session.set_xalign(0.0);
    session.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    column.append(&session);
    let label = gtk4::Label::new(Some(
        &whelk_server_client::chat::wait_label(item.label).to_uppercase(),
    ));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    column.append(&label);
    let waits_on = gtk4::Label::new(Some(&item.request.title));
    waits_on.add_css_class("whelk-row-status");
    waits_on.set_xalign(0.0);
    waits_on.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    column.append(&waits_on);
    row.set_child(Some(&column));

    let popover = gtk4::Popover::new();
    popover.set_parent(&row);
    popover.set_child(Some(&permission_card(
        app,
        &item.conversation_id,
        &item.request,
    )));
    let click = gtk4::GestureClick::new();
    {
        let popover = popover.clone();
        click.connect_released(move |_, _, _, _| popover.popup());
    }
    row.add_controller(click);
    unsafe { row.set_data("whelk-waiting-card", popover) };
    row
}

fn reload_sidebar(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    clear_rows(sidebar);
    let Ok(conversations) = app.store.borrow().conversations() else {
        return;
    };

    let offset = gtk4::glib::DateTime::now_local()
        .map(|now| now.utc_offset().as_seconds() as i32)
        .unwrap_or(0);
    sidebar.append(&conversation_masthead(conversations.len()));
    away_section(app, sidebar);
    waiting_section(app, sidebar);
    if conversations.is_empty() {
        let row = gtk4::ListBoxRow::new();
        row.set_activatable(false);
        row.set_selectable(false);
        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        column.append(&crate::tuck::empty_state(
            120,
            "Start a chat and ask anything. Your record stays on this device.",
        ));
        let start = gtk4::Button::with_label("Start a chat");
        start.add_css_class("whelk-send");
        start.set_halign(gtk4::Align::Center);
        start.connect_clicked(|button| {
            let _ = button.activate_action("whelk.start-example", None);
        });
        column.append(&start);
        row.set_child(Some(&column));
        sidebar.append(&row);
        return;
    }
    let now = now_ms();
    let groups = grouped_rows(conversations, now, offset);
    let armed: std::collections::HashSet<String> = app
        .store
        .borrow()
        .armed_conversations()
        .map(|rows| rows.into_iter().map(|row| row.conversation_id).collect())
        .unwrap_or_default();

    for (heading, rows) in groups {
        if let Some(heading) = heading {
            sidebar.append(&list_heading(&heading));
        }
        for conversation in rows {
            let row = gtk4::ListBoxRow::new();
            row.add_css_class("whelk-row");

            let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);

            let is_work = armed.contains(&conversation.id);
            let tile = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            tile.add_css_class("whelk-kind-tile");
            if is_work {
                tile.add_css_class("whelk-work");
            }
            tile.set_valign(gtk4::Align::Center);
            let glyph = gtk4::Image::from_icon_name(if is_work {
                "applications-engineering-symbolic"
            } else {
                "user-available-symbolic"
            });
            glyph.set_pixel_size(14);
            glyph.set_halign(gtk4::Align::Center);
            glyph.set_valign(gtk4::Align::Center);
            glyph.set_hexpand(true);
            tile.append(&glyph);
            line.append(&tile);

            let text_col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            text_col.set_hexpand(true);
            text_col.set_valign(gtk4::Align::Center);

            let label = gtk4::Label::new(Some(&conversation.title));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            text_col.append(&label);

            let subtitle = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            if is_work {
                let status_word = {
                    let live = app.session_live.borrow();
                    let state = live.get(&conversation.id).cloned().unwrap_or_default();
                    if state.awaiting {
                        Some(("Waiting for you", "whelk-accent-glyph"))
                    } else if state.looping || app.turn_is_running(&conversation.id) {
                        Some(("Working", "whelk-work"))
                    } else {
                        None
                    }
                };
                if let Some((word, color)) = status_word {
                    let status = gtk4::Label::new(Some(word));
                    status.add_css_class("whelk-row-status");
                    status.add_css_class(color);
                    status.set_xalign(0.0);
                    subtitle.append(&status);

                    let dot = gtk4::Label::new(Some("·"));
                    dot.add_css_class("whelk-meta");
                    subtitle.append(&dot);
                }
            }
            let time = gtk4::Label::new(Some(
                &relative_time(conversation.updated_at, now).to_uppercase(),
            ));
            time.add_css_class("whelk-label");
            time.set_xalign(0.0);
            subtitle.append(&time);
            text_col.append(&subtitle);

            line.append(&text_col);

            if conversation.pinned {
                let marker = gtk4::Label::new(Some("◆"));
                marker.add_css_class("whelk-accent-glyph");
                marker.set_valign(gtk4::Align::Center);
                line.append(&marker);
            }

            row.set_child(Some(&line));
            attach_row_menu(&row, &conversation.id, conversation.pinned);
            sidebar.append(&row);
        }
    }
}

/// Keep the sidebar's live agent status current. Every few seconds, read the
/// hub the operator runs for its session summaries, map them onto the armed
/// conversations, and redraw when the status changed. This is the Linux half of
/// the same live state Apple reads from `activeAgentState` and Android polls.
fn start_session_poll(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    poll_sessions_once(app, sidebar);
    let app = app.clone();
    let sidebar = sidebar.clone();
    glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
        poll_sessions_once(&app, &sidebar);
        glib::ControlFlow::Continue
    });
}

fn poll_sessions_once(app: &Rc<App>, sidebar: &gtk4::ListBox) {
    let by_session: std::collections::HashMap<String, String> = app
        .store
        .borrow()
        .armed_conversations()
        .map(|rows| {
            rows.into_iter()
                .map(|row| (row.session_id, row.conversation_id))
                .collect()
        })
        .unwrap_or_default();
    if by_session.is_empty() {
        if !app.session_live.borrow().is_empty() {
            app.session_live.borrow_mut().clear();
            reload_sidebar(app, sidebar);
        }
        return;
    }
    if app.session_poll_busy.get() {
        return;
    }
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let member = if server.has_api_key {
        crate::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(app, &server.id, member.clone());
    let base = server.base_url.clone();
    app.session_poll_busy.set(true);
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::list_sessions(
            &base,
            token.as_deref(),
            member.as_deref(),
        ));
    });
    let app = app.clone();
    let sidebar = sidebar.clone();
    glib::timeout_add_local(
        std::time::Duration::from_millis(60),
        move || match receiver.try_recv() {
            Ok(Ok(sessions)) => {
                let mut live = std::collections::HashMap::new();
                for summary in &sessions {
                    if let Some(conversation_id) = by_session.get(&summary.session_id) {
                        live.insert(
                            conversation_id.clone(),
                            SessionLive {
                                looping: summary.looping,
                                awaiting: summary.awaiting_you,
                            },
                        );
                    }
                }
                let changed = *app.session_live.borrow() != live;
                *app.session_live.borrow_mut() = live;
                if changed {
                    reload_sidebar(&app, &sidebar);
                }
                app.session_poll_busy.set(false);
                glib::ControlFlow::Break
            }
            Ok(Err(_)) => {
                app.session_poll_busy.set(false);
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                app.session_poll_busy.set(false);
                glib::ControlFlow::Break
            }
        },
    );
}

fn install_row_actions(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    sidebar: &gtk4::ListBox,
    transcript: &gtk4::Box,
) {
    let actions = gtk4::gio::SimpleActionGroup::new();
    let target = Some(gtk4::glib::VariantTy::STRING);

    let beside = gtk4::gio::SimpleAction::new("beside", target);
    {
        let app = app.clone();
        beside.connect_activate(move |_, id| {
            if let Some(id) = id.and_then(|id| id.str()) {
                panes::open_beside(&app, id);
            }
        });
    }
    actions.add_action(&beside);

    let pin = gtk4::gio::SimpleAction::new("pin", target);
    {
        let (app, sidebar) = (app.clone(), sidebar.clone());
        pin.connect_activate(move |_, id| {
            let Some(id) = id.and_then(|id| id.str()) else {
                return;
            };
            let pinned = app
                .store
                .borrow()
                .conversations()
                .ok()
                .and_then(|rows| rows.into_iter().find(|row| row.id == id))
                .is_some_and(|row| row.pinned);
            let _ = app.store.borrow().set_pinned(id, !pinned);
            reload_sidebar(&app, &sidebar);
        });
    }
    actions.add_action(&pin);

    let rename = gtk4::gio::SimpleAction::new("rename", target);
    {
        let (app, window, sidebar) = (app.clone(), window.clone(), sidebar.clone());
        rename.connect_activate(move |_, id| {
            let Some(id) = id.and_then(|id| id.str()) else {
                return;
            };
            present_rename(&app, &window, &sidebar, id);
        });
    }
    actions.add_action(&rename);

    let delete = gtk4::gio::SimpleAction::new("delete", target);
    {
        let (app, window, sidebar, transcript) = (
            app.clone(),
            window.clone(),
            sidebar.clone(),
            transcript.clone(),
        );
        delete.connect_activate(move |_, id| {
            let Some(id) = id.and_then(|id| id.str()) else {
                return;
            };
            present_delete(&app, &window, &sidebar, &transcript, id);
        });
    }
    actions.add_action(&delete);

    window.insert_action_group("row", Some(&actions));
}

fn present_rename(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    sidebar: &gtk4::ListBox,
    conversation_id: &str,
) {
    let current = app
        .store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
        .map(|row| row.title)
        .unwrap_or_default();

    let dialog = adw::MessageDialog::new(
        Some(window),
        Some("Rename this chat"),
        Some("The title is how you find this chat again. It changes nothing in the transcript."),
    );
    let field = gtk4::Entry::new();
    field.set_placeholder_text(Some("What this chat is about"));
    field.set_text(&current);
    field.set_margin_top(8);
    field.set_margin_bottom(8);
    field.set_margin_start(12);
    field.set_margin_end(12);
    dialog.set_extra_child(Some(&field));

    dialog.add_response("cancel", "Cancel");
    dialog.add_response("rename", "Rename it");
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");

    let (app, sidebar, id, current) = (
        app.clone(),
        sidebar.clone(),
        conversation_id.to_string(),
        current.clone(),
    );
    dialog.connect_response(None, move |_, response| {
        if response != "rename" {
            return;
        }
        let typed = field.text().trim().to_string();
        if typed.is_empty() || typed == current {
            return;
        }
        let _ = app.store.borrow().rename_conversation(&id, &typed);
        reload_sidebar(&app, &sidebar);
    });
    dialog.present();
}

fn present_delete(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    sidebar: &gtk4::ListBox,
    transcript: &gtk4::Box,
    conversation_id: &str,
) {
    let title = app
        .store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
        .map(|row| row.title)
        .unwrap_or_default();

    let mut body = delete_body(crate::sync_view::is_enabled(app));
    if conversation_mode(app, conversation_id) == SessionMode::Work {
        if let Some(why) = busy_sentence(app, conversation_id) {
            present_notice_in(transcript, &why);
            return;
        }
        body.push_str(
            "\n\nThis conversation uses an agent. Deleting it here does not stop a turn \
             already running on the server.",
        );
    }

    let dialog =
        adw::MessageDialog::new(Some(window), Some(&format!("Delete {title}?")), Some(&body));
    dialog.add_response("keep", "Keep it");
    dialog.add_response("delete", "Delete the chat");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("keep"));
    dialog.set_close_response("keep");

    let (app, sidebar, transcript, id) = (
        app.clone(),
        sidebar.clone(),
        transcript.clone(),
        conversation_id.to_string(),
    );
    dialog.connect_response(None, move |_, response| {
        if response != "delete" {
            return;
        }
        if let Err(error) = app.store.borrow().remove_conversation(&id) {
            present_failure_in(&transcript, &error.to_string());
            return;
        }
        let was_primary = app.selected.borrow().as_deref() == Some(id.as_str());
        app.set_session_panes(whelk_core::session_panes::session_panes_forget(
            app.session_panes(),
            id.clone(),
        ));
        panes::refresh(&app);
        if was_primary {
            redraw_transcripts(&app);
            let _ = transcript.activate_action("whelk.turn-state-changed", None);
        }
        app.armed.borrow_mut().remove(&id);
        reload_sidebar(&app, &sidebar);
    });
    dialog.present();
}

fn conversation_mode(app: &Rc<App>, conversation_id: &str) -> SessionMode {
    let Ok(events) = app.store.borrow().events(conversation_id) else {
        return SessionMode::Chat;
    };
    let timed: Vec<whelk_core::projection::TimedEvent> = events
        .iter()
        .map(|event| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(event.timestamp),
            event_json: event.payload.clone(),
        })
        .collect();
    let folded = whelk_core::projection::fold_event_log(timed);
    let Ok(state) = serde_json::from_str::<TranscriptState>(&folded) else {
        return SessionMode::Chat;
    };
    SessionMode::of(
        state
            .boundaries
            .last()
            .is_some_and(|boundary| boundary.armed),
    )
}

fn show_results(app: &Rc<App>, sidebar: &gtk4::ListBox, query: &str) {
    clear_rows(sidebar);
    let results = match crate::search::search(&app.store.borrow(), query) {
        Ok(results) => results,
        Err(error) => {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let label = gtk4::Label::new(Some(&error.to_string()));
            label.add_css_class("whelk-failure");
            label.set_wrap(true);
            label.set_xalign(0.0);
            row.set_child(Some(&label));
            sidebar.append(&row);
            return;
        }
    };
    if results.hits.is_empty() {
        let row = gtk4::ListBoxRow::new();
        row.set_selectable(false);
        let sentence = if query.trim().chars().count() < crate::search::MIN_QUERY_CHARS {
            format!(
                "Type at least {} characters to search.",
                crate::search::MIN_QUERY_CHARS
            )
        } else {
            "No messages match.".to_string()
        };
        let label = gtk4::Label::new(Some(&sentence));
        label.add_css_class("whelk-meta");
        label.set_xalign(0.0);
        row.set_child(Some(&label));
        sidebar.append(&row);
    }
    if results.truncated {
        let row = gtk4::ListBoxRow::new();
        row.set_selectable(false);
        let label = gtk4::Label::new(Some(&format!(
            "Searched the {} most recent chats.",
            crate::search::MAX_CONVERSATIONS
        )));
        label.add_css_class("whelk-meta");
        label.set_wrap(true);
        label.set_xalign(0.0);
        row.set_child(Some(&label));
        sidebar.append(&row);
    }
    let pinned: std::collections::HashSet<String> = app
        .store
        .borrow()
        .conversations()
        .map(|rows| {
            rows.into_iter()
                .filter(|row| row.pinned)
                .map(|row| row.id)
                .collect()
        })
        .unwrap_or_default();

    for hit in results.hits {
        let row = gtk4::ListBoxRow::new();
        row.add_css_class("whelk-row");
        let is_pinned = pinned.contains(&hit.conversation_id);

        let lines = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let marker = gtk4::Label::new(Some(if is_pinned { "\u{25C6}" } else { "" }));
        marker.add_css_class("whelk-accent-glyph");
        marker.set_width_chars(1);
        heading.append(&marker);
        let title = gtk4::Label::new(Some(&hit.conversation_title));
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        heading.append(&title);

        let who = gtk4::Label::new(Some(&role_label(hit.role)));
        who.add_css_class("whelk-label");
        who.set_xalign(0.0);

        let snippet = gtk4::Label::new(Some(&hit.snippet));
        snippet.add_css_class("whelk-prose");
        snippet.set_xalign(0.0);
        snippet.set_ellipsize(gtk4::pango::EllipsizeMode::End);

        lines.append(&heading);
        lines.append(&who);
        lines.append(&snippet);
        row.set_child(Some(&lines));
        attach_row_menu(&row, &hit.conversation_id, is_pinned);
        sidebar.append(&row);
    }
}

fn attachment_view(attachment: &crate::store::Attachment) -> gtk4::Widget {
    use gtk4::prelude::*;

    if attachment.kind == whelk_core::document::DocumentKind::Image.wire() {
        let bytes = gtk4::glib::Bytes::from(&attachment.data);
        if let Ok(texture) = gtk4::gdk::Texture::from_bytes(&bytes) {
            let picture = gtk4::Picture::for_paintable(&texture);
            picture.set_can_shrink(true);
            picture.set_halign(gtk4::Align::Start);
            picture.set_size_request(-1, 240);
            picture.set_content_fit(gtk4::ContentFit::ScaleDown);
            if let Some(name) = &attachment.filename {
                picture.set_tooltip_text(Some(name));
            }
            return picture.upcast();
        }
    }

    let name = attachment
        .filename
        .clone()
        .unwrap_or_else(|| "attachment".to_string());
    let label = gtk4::Label::new(Some(&format!(
        "{name} ({})",
        byte_size(attachment.data.len())
    )));
    label.add_css_class("whelk-mono");
    label.set_xalign(0.0);
    label.upcast()
}

fn byte_size(bytes: usize) -> String {
    const KILO: usize = 1024;
    if bytes < KILO {
        return format!("{bytes} B");
    }
    if bytes < KILO * KILO {
        return format!("{:.0} KB", bytes as f64 / KILO as f64);
    }
    format!("{:.1} MB", bytes as f64 / (KILO * KILO) as f64)
}

pub(crate) fn seal_notice(app: &Rc<App>, conversation_id: &str) -> Option<String> {
    if let Some((seen, sentence)) = app.seal_notice.borrow().as_ref() {
        if seen == conversation_id {
            return sentence.clone();
        }
    }
    let sentence = broken_seal_sentence(app, conversation_id);
    *app.seal_notice.borrow_mut() = Some((conversation_id.to_string(), sentence.clone()));
    sentence
}

pub(crate) fn broken_seal_sentence(app: &Rc<App>, conversation_id: &str) -> Option<String> {
    let report = app.store.borrow().seal_report(conversation_id).ok()?;
    whelk_core::seal::broken_sentence(&report)
}

pub(crate) fn redraw_transcripts(app: &Rc<App>) {
    app.transcripts
        .borrow_mut()
        .retain(|it| it.parent().is_some());
    rows::prune_lists(app);
    let mounted: Vec<gtk4::Box> = app.transcripts.borrow().clone();
    for transcript in mounted {
        render_transcript(app, &transcript);
    }
}

pub(crate) fn install_transcript(app: &Rc<App>, transcript: &gtk4::Box) {
    rows::install(app, transcript);
}

pub(crate) fn render_transcript(
    app: &Rc<App>,
    transcript: &gtk4::Box,
) -> Option<whelk_core::event::PermissionRequest> {
    app.refresh_cloud_badge();
    app.refresh_model_badge();
    // A notice is not an event, so the redraw every streamed write triggers
    // would erase it within a frame. The last few are put back after the
    // rows, and dropped when the person moves to another conversation.
    let shown = panes::conversation_in(app, transcript);
    let opened = rows::drawn_conversation(app, transcript) != shown;
    let kept = if opened {
        Vec::new()
    } else {
        notices_in(transcript)
    };
    let started = std::time::Instant::now();
    let parked = rows::render_transcript_rows(app, transcript);
    crate::speed::note_transcript_render(opened, started.elapsed());
    if rows::is_blank(app, transcript)
        && app
            .store
            .borrow()
            .servers()
            .is_ok_and(|rows| rows.is_empty())
    {
        transcript.append(&crate::tuck::empty_state(
            120,
            "Add a server in Settings, and this chat has somewhere to go.",
        ));
        return parked;
    }
    if rows::is_blank(app, transcript) {
        if let Some(id) = &shown {
            let armed_workspace = app
                .store
                .borrow()
                .armed_conversations()
                .ok()
                .and_then(|rows| rows.into_iter().find(|row| &row.conversation_id == id))
                .map(|row| {
                    row.workspace
                        .map(|it| it.trim().to_string())
                        .filter(|it| !it.is_empty())
                });
            if let Some(workspace) = armed_workspace {
                let sentence = match workspace {
                    Some(path) => format!(
                        "This Work session works in {path} on your server. Use \"Add a workspace\" to point at another folder or clone a repo."
                    ),
                    None => "This Work session has no folder yet. It answers and uses connectors, and reads or writes no files. Use \"Add a workspace\" to point at a folder or clone a repo.".to_string(),
                };
                transcript.append(&crate::tuck::empty_state(120, &sentence));
                return parked;
            }
        }
    }
    if shown.is_none() {
        present_notice_in(transcript, "Pick a chat, or press Ctrl+N to start one.");
        return parked;
    }
    for (sentence, failed, action) in kept.iter().rev().take(3).rev() {
        if *failed {
            present_failure_in(transcript, sentence);
        } else if let Some(action) = action {
            present_notice_action_in(transcript, sentence, *action, app);
        } else {
            present_notice_in(transcript, sentence);
        }
    }
    parked
}

pub(crate) struct ProseView {
    stream: whelk_core::markdown::MarkdownStream,
    body: gtk4::Box,
    open: Vec<gtk4::Widget>,
}

impl ProseView {
    pub(crate) fn new(text: &str) -> Self {
        let mut view = Self {
            stream: whelk_core::markdown::MarkdownStream::new(),
            body: gtk4::Box::new(gtk4::Orientation::Vertical, 8),
            open: Vec::new(),
        };
        view.show(text);
        view
    }

    pub(crate) fn show(&mut self, text: &str) {
        let chunks = self.stream.advance(text.to_string());
        for widget in self.open.drain(..) {
            self.body.remove(&widget);
        }
        if chunks.reset {
            while let Some(child) = self.body.first_child() {
                self.body.remove(&child);
            }
        }
        append_blocks(&self.body, chunks.closed);
        self.open = append_blocks(&self.body, chunks.open);
    }

    pub(crate) fn widget(&self) -> gtk4::Widget {
        self.body.clone().upcast()
    }
}

fn append_blocks(body: &gtk4::Box, text: String) -> Vec<gtk4::Widget> {
    use whelk_core::markdown::MarkdownBlock;

    let mut appended = Vec::new();
    for block in whelk_core::markdown::parse_blocks(text) {
        match block {
            MarkdownBlock::Code { language, text } => body.append(&code_block(&language, &text)),
            MarkdownBlock::Heading { level, spans } => {
                let label = span_label(&spans);
                label.add_css_class("whelk-prose");
                label.add_css_class(match level {
                    1 => "whelk-heading-1",
                    2 => "whelk-heading-2",
                    _ => "whelk-heading-3",
                });
                body.append(&label);
            }
            MarkdownBlock::Paragraph { spans } => {
                let label = span_label(&spans);
                label.add_css_class("whelk-prose");
                body.append(&label);
            }
            MarkdownBlock::Bullet { marker, spans } => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let bullet = gtk4::Label::new(Some(if marker.is_empty() {
                    whelk_core::markdown::BULLET_GLYPH
                } else {
                    marker.as_str()
                }));
                bullet.add_css_class("whelk-meta");
                bullet.set_valign(gtk4::Align::Start);
                bullet.set_xalign(1.0);
                bullet.set_width_chars(2);
                row.append(&bullet);

                let label = span_label(&spans);
                label.add_css_class("whelk-prose");
                label.set_hexpand(true);
                row.append(&label);
                body.append(&row);
            }
            MarkdownBlock::Quote { spans } => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("whelk-quote");
                let label = span_label(&spans);
                label.add_css_class("whelk-prose");
                label.set_hexpand(true);
                row.append(&label);
                body.append(&row);
            }
        }
        appended.extend(body.last_child());
    }
    appended
}

fn span_label(spans: &[whelk_core::markdown::MarkdownSpan]) -> gtk4::Label {
    use whelk_core::markdown::MarkdownSpan;

    let mut markup = String::new();
    for span in spans {
        match span {
            MarkdownSpan::Text { text } => markup.push_str(&escape_markup(text)),
            MarkdownSpan::Bold { text } => {
                markup.push_str(&format!("<b>{}</b>", escape_markup(text)))
            }
            MarkdownSpan::Italic { text } => {
                markup.push_str(&format!("<i>{}</i>", escape_markup(text)))
            }
            MarkdownSpan::Code { text } => {
                markup.push_str(&format!("<tt>{}</tt>", escape_markup(text)))
            }
            MarkdownSpan::Link { text, href } => markup.push_str(&format!(
                "<a href=\"{}\">{}</a>",
                escape_markup(href),
                escape_markup(text)
            )),
        }
    }

    let label = gtk4::Label::new(None);
    label.set_markup(&markup);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_selectable(true);
    label.connect_activate_link(|_, uri| {
        crate::host_launch::open_uri(uri);
        gtk4::glib::Propagation::Stop
    });
    label
}

fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn code_block(language: &str, code: &str) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    card.add_css_class("whelk-code");

    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name = gtk4::Label::new(Some(language));
    name.add_css_class("whelk-label");
    name.set_hexpand(true);
    name.set_xalign(0.0);
    name.set_visible(!language.is_empty());
    heading.append(&name);

    let copy = gtk4::Button::with_label("Copy");
    copy.add_css_class("whelk-row");
    {
        let code = code.to_string();
        copy.connect_clicked(move |button| {
            button.display().clipboard().set_text(&code);
            button.set_label("Copied");
            let button = button.clone();
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
                button.set_label("Copy");
            });
        });
    }
    heading.append(&copy);
    card.append(&heading);

    let text = gtk4::Label::new(None);
    text.set_markup(&highlighted_markup(
        language,
        code,
        adw::StyleManager::default().is_dark(),
    ));
    text.add_css_class("whelk-mono");
    text.set_xalign(0.0);
    text.set_selectable(true);

    {
        let (text, language, code) = (text.clone(), language.to_string(), code.to_string());
        adw::StyleManager::default().connect_dark_notify(move |manager| {
            text.set_markup(&highlighted_markup(&language, &code, manager.is_dark()));
        });
    }

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&text));
    scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
    scroll.set_propagate_natural_height(true);
    card.append(&scroll);
    crate::drag_and_drop::drag_text_out(&card, code);
    card
}

fn highlighted_markup(language: &str, code: &str, dark: bool) -> String {
    let mut markup = String::new();
    for token in whelk_core::highlight::highlight(code.to_string(), Some(language.to_string())) {
        let escaped = escape_markup(&token.text);
        let style = if matches!(token.kind, whelk_core::highlight::TokenKind::Comment) {
            " style=\"italic\""
        } else {
            ""
        };
        match syntax_color(token.kind, dark) {
            Some((color, alpha)) => markup.push_str(&format!(
                "<span foreground=\"{color}\" alpha=\"{alpha}%\"{style}>{escaped}</span>"
            )),
            None => markup.push_str(&escaped),
        }
    }
    markup
}

fn syntax_color(kind: whelk_core::highlight::TokenKind, dark: bool) -> Option<(&'static str, u8)> {
    use whelk_core::highlight::TokenKind;
    let secondary = crate::theme::Token::secondary(dark);
    let foreground = crate::theme::Token::foreground(dark);
    Some(match kind {
        TokenKind::Plain => return None,
        TokenKind::Comment => (secondary, 100),
        // A code block carries no verdict: a string in the success green or a
        // number in the failure red read as one, so both take neutral inks,
        // as the terminal client does (RD-864).
        TokenKind::Str => (secondary, 100),
        TokenKind::Number => (foreground, 100),
        TokenKind::Keyword => (foreground, 75),
        TokenKind::Type => (secondary, 100),
    })
}

fn failure_label(error: &SessionError) -> gtk4::Label {
    let sentence = error.display_message();
    let label = gtk4::Label::new(Some(&sentence));
    label.add_css_class("whelk-failure");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

fn off_connector_offer(error: &SessionError) -> Option<(String, String)> {
    if error.message_key != Some(whelk_core::event::ErrorReason::ConnectorOff) {
        return None;
    }
    let args = error.message_args.as_ref()?;
    Some((args.get("connector")?.clone(), args.get("name")?.clone()))
}

fn turn_error_row(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    error: &SessionError,
    armed: bool,
) -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    column.add_css_class("whelk-error-banner");
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let label = failure_label(error);
    label.set_hexpand(true);
    row.append(&label);
    // A bound agent session has no continue-on-another-route. When the route named
    // a time, offer a scheduled Retry that re-prompts the session; otherwise only
    // the immediate session Retry shows.
    let offers = if armed {
        route_offer::armed_offers(error, now_ms() / 1000)
    } else {
        route_offer::offers(app, error)
    };
    let off_connector = off_connector_offer(error);
    if let Some((id, name)) = off_connector {
        let enable = gtk4::Button::with_label(&format!("Turn on {name}"));
        enable.add_css_class("whelk-send-quiet");
        enable.set_valign(gtk4::Align::Start);
        let (app, transcript) = (app.clone(), transcript.clone());
        enable.connect_clicked(move |_| enable_connector_and_retry(&app, &transcript, &id));
        row.append(&enable);
    } else if offers.is_none() {
        let retry = gtk4::Button::with_label("Retry");
        retry.add_css_class("whelk-send-quiet");
        retry.set_valign(gtk4::Align::Start);
        let (app, transcript) = (app.clone(), transcript.clone());
        if armed {
            retry.connect_clicked(move |_| retry_armed_turn(&app, &transcript));
        } else {
            retry.connect_clicked(move |_| retry_last_turn(&app, &transcript));
        }
        row.append(&retry);
    }
    column.append(&row);
    if let Some(offers) = offers {
        column.append(&route_offer::actions(app, transcript, offers));
    }
    column
}

fn cancelled_turn_row(app: &Rc<App>, transcript: &gtk4::Box, armed: bool) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-cancelled-banner");
    let label = gtk4::Label::new(Some("You stopped this turn."));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    label.set_hexpand(true);
    row.append(&label);
    let retry = gtk4::Button::with_label("Retry");
    retry.add_css_class("whelk-send-quiet");
    retry.set_valign(gtk4::Align::Start);
    let (app, transcript) = (app.clone(), transcript.clone());
    if armed {
        retry.connect_clicked(move |_| retry_armed_turn(&app, &transcript));
    } else {
        retry.connect_clicked(move |_| retry_last_turn(&app, &transcript));
    }
    row.append(&retry);
    row
}

fn message_text(message: &TranscriptMessage) -> String {
    message
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Text(text) => Some(text.as_str()),
            Segment::Reasoning(_) | Segment::ToolCall(_) => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

fn message_time(when_ms: i64) -> gtk4::Label {
    let label = gtk4::Label::new(None);
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);

    let exact = gtk4::glib::DateTime::from_unix_local(when_ms / 1000)
        .ok()
        .and_then(|when| when.format("%c").ok())
        .map(|formatted| formatted.to_string())
        .unwrap_or_default();
    let relative = relative_time(when_ms, now_ms());
    label.set_text(&relative);
    label.set_tooltip_text(Some(&exact));

    let click = gtk4::GestureClick::new();
    {
        let (label, exact) = (label.clone(), exact);
        click.connect_released(move |_, _, _, _| {
            if label.text() == exact {
                label.set_text(&relative_time(when_ms, now_ms()));
            } else {
                label.set_text(&exact);
            }
        });
    }
    label.add_controller(click);
    label
}

fn relative_time(when_ms: i64, now_ms: i64) -> String {
    let seconds = (now_ms - when_ms) / 1000;
    if seconds < 60 {
        return "just now".to_string();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    let days = hours / 24;
    if days < 7 {
        return format!("{days}d");
    }
    gtk4::glib::DateTime::from_unix_local(when_ms / 1000)
        .ok()
        .and_then(|when| when.format("%x").ok())
        .map(|formatted| formatted.to_string())
        .unwrap_or_else(|| format!("{days}d"))
}

fn footer_expanded_detail(message: &TranscriptMessage) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(server) = &message.server {
        parts.push(format!("on {server}"));
    }
    if let Some(usage) = &message.usage {
        if let Some(tokens) = usage.completion_tokens.or(usage.total_tokens) {
            match (message.first_delta_at_ms, message.ended_at_ms) {
                (Some(first), Some(ended)) if ended > first => {
                    let rate = tokens as f64 / ((ended - first) as f64 / 1000.0);
                    parts.push(format!("{tokens} tokens · {rate:.0} tok/s"));
                }
                _ => parts.push(format!("{tokens} tokens")),
            }
        }
    }
    if message.stop_reason == Some(StopReason::Length) {
        parts.push("hit length limit".to_string());
    }
    parts
}

fn message_footer(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    message: &TranscriptMessage,
) -> Option<gtk4::Box> {
    let extra = footer_expanded_detail(message);
    if message.model.is_none() && message.started_at_ms.is_none() && extra.is_empty() {
        return None;
    }

    let footer = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let summary = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);

    let model_label = message.model.as_ref().map(|model| {
        let label = gtk4::Label::new(Some(model));
        label.add_css_class("whelk-mono");
        label.add_css_class("whelk-meta");
        label.set_xalign(0.0);
        label.set_selectable(true);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(28);
        summary.append(&label);
        label
    });

    if message.stop_reason == Some(StopReason::Cancelled) {
        let stopped = gtk4::Label::new(Some("· stopped"));
        stopped.add_css_class("whelk-mono");
        stopped.add_css_class("whelk-meta");
        stopped.set_xalign(0.0);
        summary.append(&stopped);
    }

    if let Some(started) = message.started_at_ms {
        summary.append(&message_time(started));
    }

    let toggle = icon_button("pan-down-symbolic", "Show model and token detail");
    toggle.add_css_class("flat");
    summary.append(&toggle);
    footer.append(&summary);

    let has_extra = !extra.is_empty();
    let expanded = gtk4::Label::new(Some(&extra.join(" · ")));
    expanded.add_css_class("whelk-mono");
    expanded.add_css_class("whelk-meta");
    expanded.set_xalign(0.0);
    expanded.set_selectable(true);
    expanded.set_wrap(true);
    expanded.set_visible(false);
    footer.append(&expanded);

    let open = std::cell::Cell::new(false);
    toggle.connect_clicked(move |button| {
        let next = !open.get();
        open.set(next);
        expanded.set_visible(next && has_extra);
        if let Some(label) = &model_label {
            label.set_ellipsize(if next {
                gtk4::pango::EllipsizeMode::None
            } else {
                gtk4::pango::EllipsizeMode::Middle
            });
        }
        button.set_icon_name(if next {
            "pan-up-symbolic"
        } else {
            "pan-down-symbolic"
        });
        let hint = if next {
            "Hide model and token detail"
        } else {
            "Show model and token detail"
        };
        button.set_tooltip_text(Some(hint));
        button.update_property(&[gtk4::accessible::Property::Label(hint)]);
    });

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let copy = gtk4::Button::with_label("Copy");
    copy.add_css_class("flat");
    let text = message.text();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk4::gdk::Display::default() {
            display.clipboard().set_text(&text);
        }
    });
    actions.append(&copy);
    let regenerate = gtk4::Button::with_label("Regenerate");
    regenerate.add_css_class("flat");
    {
        let (app, transcript) = (app.clone(), transcript.clone());
        regenerate.connect_clicked(move |_| {
            retry_last_turn(&app, &transcript);
        });
    }
    actions.append(&regenerate);
    let count = message.badged_source_count();
    if count > 0 {
        let sources = gtk4::Label::new(Some(&format!("{count} sources")));
        sources.add_css_class("whelk-mono");
        sources.add_css_class("whelk-meta");
        sources.set_hexpand(true);
        sources.set_halign(gtk4::Align::End);
        actions.append(&sources);
    }
    footer.append(&actions);

    Some(footer)
}

fn reasoning_view(thought: &str) -> gtk4::Expander {
    let expander = gtk4::Expander::new(Some("Reasoning"));
    let body = gtk4::Label::new(Some(thought));
    body.add_css_class("whelk-prose");
    body.add_css_class("whelk-meta");
    body.set_wrap(true);
    body.set_xalign(0.0);
    body.set_selectable(true);
    body.set_margin_top(4);
    body.set_margin_start(8);
    expander.set_child(Some(&body));
    expander
}

fn boundary_divider(boundary: &whelk_core::projection::TranscriptBoundary) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-boundary");
    row.set_margin_top(8);
    row.set_margin_bottom(8);

    let label = gtk4::Label::new(Some(if boundary.armed {
        "Using"
    } else {
        "Continued as chat"
    }));
    label.add_css_class("whelk-meta");
    if boundary.armed {
        label.add_css_class("whelk-work");
    }
    row.append(&label);

    if boundary.armed {
        let mut detail: Vec<String> = Vec::new();
        if let Some(host) = &boundary.host {
            detail.push(host.clone());
        }
        if let Some(workspace) = &boundary.workspace {
            detail.push(workspace.clone());
        }
        if !detail.is_empty() {
            let where_it_ran = gtk4::Label::new(Some(&detail.join(" · ")));
            where_it_ran.add_css_class("whelk-mono");
            where_it_ran.add_css_class("whelk-meta");
            where_it_ran.set_hexpand(true);
            where_it_ran.set_xalign(0.0);
            where_it_ran.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            row.append(&where_it_ran);
        }
    }
    row
}

fn turn_indicator(phase: &whelk_core::projection::SessionPhase) -> Option<gtk4::Label> {
    use whelk_core::projection::SessionPhase;
    let sentence = match phase {
        SessionPhase::Idle => return None,
        SessionPhase::Accepted { model: Some(model) } => format!("Waiting for {model}…"),
        SessionPhase::Accepted { model: None } => "Waiting for the server…".to_string(),
        SessionPhase::Streaming => "Answering".to_string(),
        SessionPhase::AwaitingApproval => return None,
        SessionPhase::Failed => return None,
    };
    let label = gtk4::Label::new(Some(&sentence));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    Some(label)
}

pub(crate) fn patch_view(patch: &str) -> gtk4::Box {
    use whelk_core::diff::PatchLineKind;

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.add_css_class("whelk-code");
    for line in whelk_core::diff::classify_patch(patch.to_string()) {
        let label = gtk4::Label::new(Some(&line.text));
        label.add_css_class("whelk-mono");
        label.set_xalign(0.0);
        label.set_selectable(true);
        label.add_css_class(match line.kind {
            PatchLineKind::Addition => "whelk-added",
            PatchLineKind::Deletion => "whelk-removed",
            PatchLineKind::Header | PatchLineKind::Meta => "whelk-meta",
            PatchLineKind::Context => "whelk-prose",
        });
        body.append(&label);
    }
    body
}

fn tool_part_view(part: &whelk_core::event::ToolResultPart) -> gtk4::Widget {
    use whelk_core::event::ToolResultPart;

    match part {
        ToolResultPart::Diff { path, diff } => {
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let name = gtk4::Label::new(Some(path));
            name.add_css_class("whelk-mono");
            name.add_css_class("whelk-meta");
            name.set_xalign(0.0);
            name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            body.append(&name);
            body.append(&patch_view(diff));
            body.upcast()
        }
        ToolResultPart::Terminal {
            command,
            output,
            exit_code,
        } => {
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            if let Some(command) = command {
                let line = gtk4::Label::new(Some(&format!("$ {command}")));
                line.add_css_class("whelk-mono");
                line.set_xalign(0.0);
                line.set_selectable(true);
                body.append(&line);
            }
            let text = gtk4::Label::new(Some(output));
            text.add_css_class("whelk-mono");
            text.set_xalign(0.0);
            text.set_wrap(true);
            text.set_selectable(true);
            body.append(&text);
            if let Some(code) = exit_code.filter(|code| *code != 0) {
                let status = gtk4::Label::new(Some(&format!("exited {code}")));
                status.add_css_class("whelk-failure");
                status.add_css_class("whelk-mono");
                status.set_xalign(0.0);
                body.append(&status);
            }
            body.upcast()
        }
        ToolResultPart::Text { text } => {
            let label = gtk4::Label::new(Some(text));
            label.add_css_class("whelk-prose");
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_selectable(true);
            label.upcast()
        }
        ToolResultPart::Image { media_type, data } => tool_image_view(media_type, data),
    }
}

fn tool_image_view(media_type: &str, data: &str) -> gtk4::Widget {
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    frame.add_css_class("whelk-tool-image");
    frame.set_halign(gtk4::Align::Start);
    let bytes = gtk4::glib::Bytes::from_owned(gtk4::glib::base64_decode(data));
    if let Ok(texture) = gtk4::gdk::Texture::from_bytes(&bytes) {
        let picture = gtk4::Picture::for_paintable(&texture);
        picture.set_can_shrink(true);
        picture.set_halign(gtk4::Align::Start);
        picture.set_size_request(-1, 240);
        picture.set_content_fit(gtk4::ContentFit::ScaleDown);
        picture.set_tooltip_text(Some(media_type));
        frame.append(&picture);
    } else {
        let label = gtk4::Label::new(Some(&format!(
            "Can't show this {media_type} image. The data did not decode. Open the raw result to read it."
        )));
        label.add_css_class("whelk-prose");
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_selectable(true);
        frame.append(&label);
    }
    frame.upcast()
}

fn attach_message_menu(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    row: &gtk4::Box,
    conversation_id: &str,
    message_id: &whelk_core::event::MessageId,
    text: &str,
) {
    let watched = conversation_id.is_empty();
    let menu = gtk4::gio::Menu::new();
    menu.append(Some("Copy"), Some("message.copy"));
    if !watched {
        menu.append(Some("Fork from here"), Some("message.fork"));
        menu.append(Some("Mark good"), Some("message.good"));
        menu.append(Some("Mark bad"), Some("message.bad"));
        menu.append(Some("Correct\u{2026}"), Some("message.correct"));
    }

    let actions = gtk4::gio::SimpleActionGroup::new();

    let copy = gtk4::gio::SimpleAction::new("copy", None);
    {
        let (row, text) = (row.clone(), text.to_string());
        copy.connect_activate(move |_, _| {
            row.display().clipboard().set_text(&text);
        });
    }
    actions.add_action(&copy);
    if watched {
        attach_menu_popover(row, &menu, &actions);
        return;
    }

    let fork = gtk4::gio::SimpleAction::new("fork", None);
    {
        let (app, transcript, conversation_id, message_id) = (
            app.clone(),
            transcript.clone(),
            conversation_id.to_string(),
            message_id.clone(),
        );
        fork.connect_activate(move |_, _| {
            fork_conversation(&app, &transcript, &conversation_id, &message_id);
        });
    }
    actions.add_action(&fork);
    for (name, kind) in [
        ("good", whelk_core::event::VerdictKind::Accept),
        ("bad", whelk_core::event::VerdictKind::Reject),
    ] {
        let action = gtk4::gio::SimpleAction::new(name, None);
        let (app, transcript, conversation_id, message_id) = (
            app.clone(),
            transcript.clone(),
            conversation_id.to_string(),
            message_id.clone(),
        );
        action.connect_activate(move |_, _| {
            judge_message(&app, &transcript, &conversation_id, &message_id, kind, None);
        });
        actions.add_action(&action);
    }
    let correct = gtk4::gio::SimpleAction::new("correct", None);
    {
        let (app, transcript, conversation_id, message_id) = (
            app.clone(),
            transcript.clone(),
            conversation_id.to_string(),
            message_id.clone(),
        );
        correct.connect_activate(move |_, _| {
            present_correction(&app, &transcript, &conversation_id, &message_id);
        });
    }
    actions.add_action(&correct);
    attach_menu_popover(row, &menu, &actions);
}

fn attach_menu_popover(
    row: &gtk4::Box,
    menu: &gtk4::gio::Menu,
    actions: &gtk4::gio::SimpleActionGroup,
) {
    row.insert_action_group("message", Some(actions));

    let popover = gtk4::PopoverMenu::from_model(Some(menu));
    popover.set_parent(row);
    popover.set_has_arrow(false);

    let click = gtk4::GestureClick::new();
    click.set_button(3);
    {
        let popover = popover.clone();
        click.connect_pressed(move |_, _, x, y| {
            popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        });
    }
    row.add_controller(click);
    unsafe { row.set_data("whelk-menu", popover) };
}

#[allow(clippy::too_many_arguments)]
fn install_app_menu(
    application: &adw::Application,
    window: &adw::ApplicationWindow,
    header: &adw::HeaderBar,
    app: &Rc<App>,
    sidebar: &gtk4::ListBox,
    transcript: &gtk4::Box,
    new_chat: &gtk4::Button,
    servers: &gtk4::Button,
    presets: &gtk4::Button,
    usage: &gtk4::Button,
    export: &gtk4::Button,
    settings: &gtk4::Button,
) {
    let menu = gtk4::gio::Menu::new();

    let conversation = gtk4::gio::Menu::new();
    conversation.append(Some("New chat"), Some("app.new-chat"));
    conversation.append(Some("Open last chat beside"), Some("app.open-beside"));
    conversation.append(Some("Export as Markdown"), Some("app.export"));
    conversation.append(Some("Export as JSON"), Some("app.export-json"));
    menu.append_section(None, &conversation);

    let places = gtk4::gio::Menu::new();
    places.append(Some("Settings"), Some("app.settings"));
    places.append(Some("Servers"), Some("app.servers"));
    places.append(Some("Projects"), Some("app.presets"));
    places.append(Some("Usage"), Some("app.usage"));
    menu.append_section(None, &places);

    let about = gtk4::gio::Menu::new();
    about.append(Some("About Whelk"), Some("app.about"));
    about.append(Some("Quit"), Some("app.quit"));
    menu.append_section(None, &about);

    let button = gtk4::MenuButton::new();
    button.set_icon_name("open-menu-symbolic");
    button.set_tooltip_text(Some("Main menu"));
    button.set_menu_model(Some(&menu));
    header.pack_end(&button);

    let quit = gtk4::gio::SimpleAction::new("quit", None);
    {
        let application = application.clone();
        quit.connect_activate(move |_, _| application.quit());
    }
    application.add_action(&quit);

    let about_action = gtk4::gio::SimpleAction::new("about", None);
    {
        let window = window.clone();
        about_action.connect_activate(move |_, _| present_about(&window));
    }
    application.add_action(&about_action);

    for (name, button) in [
        ("new-chat", new_chat),
        ("servers", servers),
        ("presets", presets),
        ("usage", usage),
        ("export", export),
        ("settings", settings),
    ] {
        let action = gtk4::gio::SimpleAction::new(name, None);
        let button = button.clone();
        action.connect_activate(move |_, _| button.emit_clicked());
        application.add_action(&action);
    }

    let export_json_action = gtk4::gio::SimpleAction::new("export-json", None);
    {
        let (app, window, transcript) = (app.clone(), window.clone(), transcript.clone());
        export_json_action.connect_activate(move |_, _| {
            let Some(id) = app.selected.borrow().clone() else {
                return;
            };
            export_conversation(&app, &window, &transcript, &id, ExportFormat::Json);
        });
    }
    application.add_action(&export_json_action);

    let open =
        gtk4::gio::SimpleAction::new("open-conversation", Some(gtk4::glib::VariantTy::STRING));
    {
        let (app, window, sidebar, transcript) = (
            app.clone(),
            window.clone(),
            sidebar.clone(),
            transcript.clone(),
        );
        open.connect_activate(move |_, id| {
            let Some(id) = id.and_then(|id| id.str()) else {
                return;
            };
            *app.selected.borrow_mut() = Some(id.to_string());
            render_transcript(&app, &transcript);
            reload_sidebar(&app, &sidebar);
            let _ = transcript.activate_action("whelk.turn-state-changed", None);
            window.present();
        });
    }
    application.add_action(&open);

    let beside = gtk4::gio::SimpleAction::new("open-beside", None);
    {
        let app = app.clone();
        beside.connect_activate(move |_, _| panes::open_previous_beside(&app));
    }
    application.add_action(&beside);

    // A notification button answers the parked question without opening the
    // window; the card, if it is drawn, follows the record.
    if let Ok(triple) = gtk4::glib::VariantTy::new("(sss)") {
        let answer = gtk4::gio::SimpleAction::new("answer-permission", Some(triple));
        let (app, transcript) = (app.clone(), transcript.clone());
        answer.connect_activate(move |_, value| {
            let Some((conversation_id, request_id, option_id)) =
                value.and_then(|value| value.get::<(String, String, String)>())
            else {
                return;
            };
            withdraw_permission_notice(&transcript, &conversation_id);
            send_permission_answer(&app, &transcript, &conversation_id, &request_id, &option_id);
        });
        application.add_action(&answer);
    }

    application.set_accels_for_action("app.new-chat", &["<Ctrl>n"]);
    application.set_accels_for_action("app.open-beside", &["<Ctrl><Shift>o"]);
    application.set_accels_for_action("app.settings", &["<Ctrl>comma"]);
    application.set_accels_for_action("app.export", &["<Ctrl>e"]);
    application.set_accels_for_action("app.quit", &["<Ctrl>q"]);
}

fn present_about(window: &adw::ApplicationWindow) {
    let about = adw::AboutWindow::new();
    about.set_transient_for(Some(window));
    about.set_application_name("Whelk");
    about.set_application_icon("app.whelk.Whelk");
    about.set_developer_name("Grazier Ventures LLC");
    about.set_version(env!("CARGO_PKG_VERSION"));
    about.set_comments(&format!("whelk-core {}", whelk_core::version()));
    about.set_copyright(whelk_core::licensing::COPYRIGHT);
    about.set_license_type(gtk4::License::Custom);
    about.set_license(&format!(
        "{}\n\n{}",
        whelk_core::licensing::APP_LICENSE,
        whelk_core::licensing::PLATFORM_LICENSE
    ));
    about.add_legal_section(
        "Third-party software",
        None,
        gtk4::License::Custom,
        Some(whelk_core::licensing::NOTICES),
    );
    about.set_website("https://getwhelk.com");
    about.add_link("Documentation", "https://getwhelk.com/docs");
    about.add_link("Privacy", "https://getwhelk.com/privacy");
    about.add_link("Get help", "https://getwhelk.com/support");
    about.connect_activate_link(|_, uri| {
        crate::host_launch::open_uri(uri);
        true
    });
    about.present();
}

fn parked_permission(
    app: &Rc<App>,
    conversation_id: &str,
) -> Option<whelk_core::event::PermissionRequest> {
    let events = app.store.borrow().events(conversation_id).ok()?;
    let timed: Vec<whelk_core::projection::TimedEvent> = events
        .iter()
        .map(|event| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(event.timestamp),
            event_json: event.payload.clone(),
        })
        .collect();
    let folded = whelk_core::projection::fold_event_log(timed);
    serde_json::from_str::<TranscriptState>(&folded)
        .ok()?
        .pending_permission
}

fn notify_permission_parked(
    app: &Rc<App>,
    anchor: &gtk4::Box,
    conversation_id: &str,
    request: &whelk_core::event::PermissionRequest,
) {
    let Some(window) = anchor
        .root()
        .and_then(|root| root.downcast::<adw::ApplicationWindow>().ok())
    else {
        return;
    };
    // The card on screen is the notice when the conversation is selected in a
    // window the person is looking at; a minimized or unfocused window is not.
    if app.selected.borrow().as_deref() == Some(conversation_id) && window.is_active() {
        return;
    }
    let Some(application) = window.application() else {
        return;
    };
    let title = app
        .store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
        .map(|row| row.title)
        .unwrap_or_else(|| "A conversation".to_string());

    let notification = gtk4::gio::Notification::new(&title);
    notification.set_body(Some(&request.title));
    notification.set_default_action_and_target_value(
        "app.open-conversation",
        Some(&conversation_id.to_variant()),
    );
    for option in request
        .options
        .iter()
        .filter(|option| option.id.0 != "always_kind")
        .take(3)
    {
        notification.add_button_with_target_value(
            &option.label,
            "app.answer-permission",
            Some(
                &(
                    conversation_id.to_string(),
                    request.request_id.0.clone(),
                    option.id.0.clone(),
                )
                    .to_variant(),
            ),
        );
    }
    notification.set_priority(gtk4::gio::NotificationPriority::High);
    application.send_notification(Some(conversation_id), &notification);
}

fn withdraw_permission_notice(anchor: &gtk4::Box, conversation_id: &str) {
    if let Some(application) = anchor
        .root()
        .and_then(|root| root.downcast::<adw::ApplicationWindow>().ok())
        .and_then(|window| window.application())
    {
        application.withdraw_notification(conversation_id);
    }
}

fn icon_button(icon: &str, label: &str) -> gtk4::Button {
    let button = gtk4::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk4::accessible::Property::Label(label)]);
    button
}

fn event_json(app: &Rc<App>, conversation_id: &str) -> Vec<String> {
    app.store
        .borrow()
        .events(conversation_id)
        .map(|events| events.into_iter().map(|event| event.payload).collect())
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum ExportFormat {
    Markdown,
    Json,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            ExportFormat::Markdown => "md",
            ExportFormat::Json => "json",
        }
    }
}

fn export_conversation(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    transcript: &gtk4::Box,
    conversation_id: &str,
    format: ExportFormat,
) {
    let title = app
        .store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
        .map(|row| row.title)
        .unwrap_or_else(|| "Chat".to_string());

    let body = match format {
        ExportFormat::Markdown => whelk_core::export::export_markdown(
            event_json(app, conversation_id),
            title.clone(),
            whelk_core::export::SpeakerLabels {
                user: "You".to_string(),
                assistant: "Assistant".to_string(),
                system: "System".to_string(),
                tool_result: "Result".to_string(),
            },
        ),
        ExportFormat::Json => {
            whelk_core::export::export_json(event_json(app, conversation_id), title.clone())
        }
    };

    if body.trim().is_empty() {
        present_failure_in(
            transcript,
            "That chat could not be read, so there was nothing to export.",
        );
        return;
    }

    let dialog = gtk4::FileDialog::new();
    dialog.set_title("Export chat");
    dialog.set_initial_name(Some(&format!(
        "{}.{}",
        whelk_core::export::safe_file_name(title.clone()),
        format.extension()
    )));
    let window = window.clone();
    let transcript = transcript.clone();
    dialog.save(Some(&window), gtk4::gio::Cancellable::NONE, move |answer| {
        let Ok(file) = answer else {
            return;
        };
        let Some(path) = file.path() else {
            present_failure_in(
                &transcript,
                "That destination has no path this client can write to.",
            );
            return;
        };
        if let Err(error) = std::fs::write(&path, body) {
            present_failure_in(
                &transcript,
                &format!("{} was not written: {error}", path.display()),
            );
        }
    });
}

fn judge_message(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    message_id: &whelk_core::event::MessageId,
    kind: whelk_core::event::VerdictKind,
    correction: Option<String>,
) {
    let armed = app.armed.borrow().get(conversation_id).map(|armed| {
        (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        )
    });
    if let Some((base_url, token, member, session_id)) = armed {
        let message_id = message_id.0.clone();
        let transcript = transcript.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::verdict(
                &base_url,
                token.as_deref(),
                member.as_deref(),
                &session_id,
                &message_id,
                kind.wire(),
                correction.as_deref(),
                None,
            ));
        });
        gtk4::glib::timeout_add_local(
            std::time::Duration::from_millis(100),
            move || match receiver.try_recv() {
                Ok(Ok(())) => gtk4::glib::ControlFlow::Break,
                Ok(Err(end)) => {
                    present_failure_in(&transcript, &whelk_server_client::sentence_for_end(&end));
                    gtk4::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
            },
        );
        return;
    }
    let event = whelk_core::event::SessionEvent::Verdict(whelk_core::event::Verdict {
        message_id: message_id.clone(),
        tool_call_id: None,
        verdict: kind,
        correction,
        prompt: None,
        approver: None,
        model: None,
        route: None,
        sources: Vec::new(),
    });
    if let Ok(json) = serde_json::to_string(&event) {
        append_events(app, conversation_id, vec![json]);
    }
}

fn present_correction(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    message_id: &whelk_core::event::MessageId,
) {
    let window = gtk4::Window::builder()
        .title("Correct the answer")
        .modal(true)
        .default_width(420)
        .build();
    if let Some(root) = transcript.root().and_downcast::<gtk4::Window>() {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let prompt = gtk4::Label::new(Some("What the answer should have been"));
    prompt.set_xalign(0.0);
    body.append(&prompt);
    let text = gtk4::TextView::new();
    text.set_wrap_mode(gtk4::WrapMode::WordChar);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_min_content_height(140);
    scroller.set_child(Some(&text));
    body.append(&scroller);
    let record = gtk4::Button::with_label("Record the correction");
    body.append(&record);
    {
        let (app, transcript, conversation_id, message_id, window, text) = (
            app.clone(),
            transcript.clone(),
            conversation_id.to_string(),
            message_id.clone(),
            window.clone(),
            text.clone(),
        );
        record.connect_clicked(move |_| {
            let buffer = text.buffer();
            let correction = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .trim()
                .to_string();
            if correction.is_empty() {
                return;
            }
            judge_message(
                &app,
                &transcript,
                &conversation_id,
                &message_id,
                whelk_core::event::VerdictKind::Corrected,
                Some(correction),
            );
            window.close();
        });
    }
    window.set_child(Some(&body));
    window.present();
}

fn fork_conversation(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    after_message: &whelk_core::event::MessageId,
) {
    let branch = copy_of(app, conversation_id, |title| format!("{title} (branch)"));
    let outcome =
        app.store
            .borrow_mut()
            .fork_conversation(conversation_id, &after_message.0, &branch);
    match outcome {
        Ok(None) => open_copy(app, transcript, &branch.id),
        Ok(Some(refusal)) => present_failure_in(transcript, fork_refusal_sentence(refusal)),
        Err(error) => present_failure_in(transcript, &error.to_string()),
    }
}

fn start_sealed_copy(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str) {
    let copy = copy_of(app, conversation_id, |title| title.to_string());
    let outcome = app
        .store
        .borrow_mut()
        .start_sealed_copy(conversation_id, &copy);
    match outcome {
        Ok(None) => open_copy(app, transcript, &copy.id),
        Ok(Some(whelk_core::fork::ForkRefusal::TurnUnfinished)) => present_failure_in(
            transcript,
            "No message in this conversation finished, so there is nothing to copy. The record \
             is unchanged.",
        ),
        Ok(Some(refusal)) => present_failure_in(transcript, fork_refusal_sentence(refusal)),
        Err(error) => present_failure_in(transcript, &error.to_string()),
    }
}

fn fork_refusal_sentence(refusal: whelk_core::fork::ForkRefusal) -> &'static str {
    match refusal {
        whelk_core::fork::ForkRefusal::TurnUnfinished => {
            "That turn has not finished, so there is nothing settled to branch from. \
             Wait for the answer, then fork it."
        }
        whelk_core::fork::ForkRefusal::UnreadableLog => {
            "Part of this conversation could not be read, so a copy of it would not be \
             the same conversation. The record is unchanged."
        }
    }
}

fn copy_of(app: &Rc<App>, conversation_id: &str, title: impl Fn(&str) -> String) -> Conversation {
    let now = now_ms();
    let source = app
        .store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id));
    Conversation {
        id: mint_id("conv"),
        title: source
            .as_ref()
            .map(|row| title(&row.title))
            .unwrap_or_else(|| "Branch".to_string()),
        created_at: now,
        updated_at: now,
        pinned: false,
        server_id: source.as_ref().and_then(|row| row.server_id.clone()),
        model_id: source.as_ref().and_then(|row| row.model_id.clone()),
        system_prompt: source.as_ref().and_then(|row| row.system_prompt.clone()),
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    }
}

fn open_copy(app: &Rc<App>, transcript: &gtk4::Box, id: &str) {
    *app.selected.borrow_mut() = Some(id.to_string());
    render_transcript(app, transcript);
    let _ = transcript.activate_action("whelk.turn-state-changed", None);
    transcript
        .activate_action("whelk.conversations-changed", None)
        .ok();
}

fn seal_notice_panel(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    sentence: &str,
) -> gtk4::Box {
    let panel = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    for (text, class) in [
        (sentence.to_string(), "whelk-failure"),
        (whelk_core::seal::seal_meaning_sentence(), "whelk-notice"),
    ] {
        let label = gtk4::Label::new(Some(&text));
        label.add_css_class(class);
        label.set_wrap(true);
        label.set_xalign(0.0);
        panel.append(&label);
    }
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let keep = gtk4::Button::with_label("Keep reading");
    let export = gtk4::Button::with_label("Export as is");
    let copy = gtk4::Button::with_label("Start a new sealed chat from here");
    {
        let (app, transcript, id) = (app.clone(), transcript.clone(), conversation_id.to_string());
        keep.connect_clicked(move |_| {
            *app.seal_notice.borrow_mut() = Some((id.clone(), None));
            render_transcript(&app, &transcript);
        });
    }
    {
        let (app, transcript, id) = (app.clone(), transcript.clone(), conversation_id.to_string());
        export.connect_clicked(move |_| {
            if let Some(window) = transcript
                .root()
                .and_then(|root| root.downcast::<adw::ApplicationWindow>().ok())
            {
                export_conversation(&app, &window, &transcript, &id, ExportFormat::Markdown);
            }
        });
    }
    {
        let (app, transcript, id) = (app.clone(), transcript.clone(), conversation_id.to_string());
        copy.connect_clicked(move |_| start_sealed_copy(&app, &transcript, &id));
    }
    for button in [&keep, &export, &copy] {
        actions.append(button);
    }
    panel.append(&actions);
    panel
}

fn role_label(role: Role) -> String {
    match role {
        Role::User => "YOU".to_string(),
        Role::Assistant => "ASSISTANT".to_string(),
        Role::System => "SYSTEM".to_string(),
        Role::Tool => "TOOL".to_string(),
        Role::Unknown => String::new(),
    }
}

fn title_from_first_message(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    text: &str,
    attachments: &[whelk_record::attachment::Attachment],
) {
    {
        let store = app.store.borrow();
        let Ok(Some(conversation)) = store.conversation_by_id(conversation_id) else {
            return;
        };
        if conversation.title != whelk_core::conversation_title::NEW_CONVERSATION_TITLE {
            return;
        }
        let title = whelk_core::conversation_title::first_message_title(
            text.to_string(),
            attachments.iter().find_map(|it| it.filename.clone()),
            "Attachment".to_string(),
        );
        if store.rename_conversation(conversation_id, &title).is_err() {
            return;
        }
    }
    let _ = transcript.activate_action("whelk.conversations-changed", None);
}

pub(crate) fn send_message(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    text: String,
) {
    let Some(conversation_id) = panes::conversation_in(app, transcript) else {
        return;
    };

    let trimmed = text.trim();
    if trimmed == "/effort" || trimmed.starts_with("/effort ") {
        let level = trimmed.strip_prefix("/effort").unwrap_or_default().trim();
        set_conversation_effort(app, transcript, entry, &conversation_id, level);
        return;
    }

    if trimmed == "/watch" || trimmed.starts_with("/watch ") {
        let link = trimmed.strip_prefix("/watch").unwrap_or_default().trim();
        crate::watch_view::present(app, transcript, link);
        entry.set_text("");
        return;
    }

    if trimmed == "/council" || trimmed.starts_with("/council ") {
        let prompt = trimmed
            .strip_prefix("/council")
            .unwrap_or_default()
            .trim()
            .to_string();
        crate::council_view::present(app, transcript, &conversation_id, prompt);
        entry.set_text("");
        return;
    }

    if trimmed == "/research" || trimmed.starts_with("/research ") {
        let arg = trimmed.strip_prefix("/research").unwrap_or_default().trim();
        let on = match arg {
            "off" => false,
            "on" => true,
            _ => !conversation_research(app, &conversation_id),
        };
        set_conversation_research(app, &conversation_id, on);
        entry.set_text("");
        present_notice_in(
            transcript,
            if on {
                "Research is on for this chat. Each turn routes to the research model on a Whelk Server."
            } else {
                "Research is off for this chat. Each turn routes by its content."
            },
        );
        return;
    }

    match whelk_core::composer::parse_command(&text) {
        whelk_core::composer::ComposerInput::Message => {
            dismiss_notices_in(transcript);
            app.retry_at.replace(None);
        }
        whelk_core::composer::ComposerInput::Invalid { refusal, args } => {
            present_notice_in(transcript, &command_refusal_sentence(refusal, &args));
            return;
        }
        whelk_core::composer::ComposerInput::Net { action } => {
            entry.set_text("");
            if let whelk_core::composer::NetAction::Status = action {
                present_notice_in(
                    transcript,
                    &crate::overlay_view::sentence(&crate::overlay::state()),
                );
                return;
            }
            let Some(inputs) = crate::overlay::inputs(app) else {
                present_notice_action_in(
                    transcript,
                    crate::overlay_view::NO_SERVER,
                    NoticeAction::AddServer,
                    app,
                );
                return;
            };
            present_notice_in(transcript, crate::overlay_view::waiting_for(action));
            let (sender, receiver) = std::sync::mpsc::channel::<String>();
            std::thread::spawn(move || {
                let said = match action {
                    whelk_core::composer::NetAction::Join => {
                        crate::overlay_view::sentence(&crate::overlay::join_with(&inputs))
                    }
                    whelk_core::composer::NetAction::Leave => {
                        crate::overlay_view::sentence(&crate::overlay::leave_with(&inputs))
                    }
                    _ => crate::overlay::open_port_with(&inputs),
                };
                let _ = sender.send(said);
            });
            let transcript = transcript.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                let said = match receiver.try_recv() {
                    Ok(said) => said,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk4::glib::ControlFlow::Continue
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        "That did not finish, and nothing changed. Try again.".to_string()
                    }
                };
                present_notice_in(&transcript, &said);
                gtk4::glib::ControlFlow::Break
            });
            return;
        }
        whelk_core::composer::ComposerInput::Loop { command } => {
            run_loop_command(app, transcript, entry, &conversation_id, command);
            return;
        }
        whelk_core::composer::ComposerInput::Stop => {
            run_stop_command(app, transcript, entry, &conversation_id);
            return;
        }
        whelk_core::composer::ComposerInput::Spend => {
            run_spend_command(app, transcript, &conversation_id);
            return;
        }
        whelk_core::composer::ComposerInput::Model { model } => {
            switch_model(app, transcript, entry, &conversation_id, &model);
            return;
        }
        whelk_core::composer::ComposerInput::Folder { action } => {
            run_folder_command(app, transcript, entry, action);
            return;
        }
    }
    let attachments: Vec<whelk_record::attachment::Attachment> = app
        .pending
        .borrow_mut()
        .remove(&conversation_id)
        .unwrap_or_default();
    title_from_first_message(app, transcript, &conversation_id, &text, &attachments);
    let documents: Vec<_> = attachments.iter().map(|a| a.as_document()).collect();
    let text = whelk_core::document::prompt_with_documents(&text, &documents);
    if follow_ups::queues(app, &conversation_id, &folded_state(app, &conversation_id)) {
        entry.set_text("");
        follow_ups::queue(app, transcript, &conversation_id, text, &attachments);
        return;
    }
    let mention_snapshots = resolve_mentions(app, &conversation_id, &text);
    // A dropped driver does not turn an armed conversation into a plain chat.
    reattach(app, transcript, &conversation_id);
    let armed = app.armed.borrow().get(&conversation_id).map(|armed| {
        (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        )
    });
    if let Some((base, token, member, session_id)) = armed {
        let text = match whelk_record::archive::board_note(&app.store.borrow(), &conversation_id) {
            Some(note) => format!("{note}\n\n{text}"),
            None => text,
        };
        let images = turn_images(&attachments);
        let transcript = transcript.clone();
        let entry = entry.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::send_turn(
                &base,
                token.as_deref(),
                member.as_deref(),
                &session_id,
                &text,
                &images,
                None,
            ));
        });
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            let Ok(answer) = receiver.try_recv() else {
                return gtk4::glib::ControlFlow::Continue;
            };
            match answer {
                // The composer keeps the message until the server has it.
                Ok(sent) => {
                    entry.set_text("");
                    if sent.images_withheld {
                        present_failure_in(&transcript, IMAGES_WITHHELD);
                    }
                }
                Err(end) => {
                    present_failure_in(&transcript, &whelk_server_client::sentence_for_end(&end))
                }
            }
            gtk4::glib::ControlFlow::Break
        });
        return;
    }
    let task = turn_task(app, &conversation_id, &text);
    let start = match begin_chat_turn(app, transcript, &conversation_id, task) {
        BeginTurn::Start(start) => start,
        BeginTurn::NoModel(server_name) => {
            entry.set_text("");
            record_no_model_known(
                app,
                transcript,
                &conversation_id,
                &text,
                mention_snapshots,
                &server_name,
            );
            return;
        }
        BeginTurn::Blocked => return,
    };
    entry.set_text("");
    let now = start.now;
    let user_message_id = format!("m-{now}-u");

    let snapshots: Vec<whelk_core::event::ContextSnapshot> = mention_snapshots
        .into_iter()
        .map(|mut snapshot| {
            snapshot.message_id = whelk_core::event::MessageId::from(user_message_id.as_str());
            snapshot
        })
        .collect();
    let text = whelk_core::mention::prompt_with_mentions(&text, &snapshots);
    let mut events = user_turn(&user_message_id, &text);
    events.extend(
        snapshots
            .into_iter()
            .map(whelk_core::event::SessionEvent::ContextSnapshot),
    );
    let events = events;
    {
        let mut store = app.store.borrow_mut();
        let rows: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let payload = serde_json::to_string(event).ok()?;
                Some((event.type_tag().to_string(), payload))
            })
            .collect();
        let _ = store.append_batch(&conversation_id, now, &rows);

        for (index, attachment) in attachments.iter().enumerate() {
            let row = crate::store::Attachment {
                id: format!("att-{user_message_id}-{index}"),
                conversation_id: conversation_id.clone(),
                message_id: user_message_id.clone(),
                kind: attachment.kind.wire().to_string(),
                mime_type: attachment.mime_type.clone(),
                filename: attachment.filename.clone(),
                data: attachment.bytes.clone(),
                created_at: now,
            };
            let _ = store.add_attachment(&row);
        }
    }
    render_transcript(app, transcript);

    let mut history = history_for(app, &conversation_id);
    if !history.iter().any(|(role, _)| role == "user") || !ends_with_this_turn(&history, &text) {
        history.push(("user".to_string(), text.clone()));
    }
    stream_chat_turn(app, transcript, conversation_id, start, history, None);
}

struct ChatTurnStart {
    now: i64,
    assistant_message_id: String,
    endpoint: String,
    dialect: String,
    model: String,
    system_prompt: Option<String>,
    api_key: Option<String>,
    turn: RunningTurn,
}

enum BeginTurn {
    Start(ChatTurnStart),
    NoModel(String),
    Blocked,
}

fn conversation_research(app: &App, conversation_id: &str) -> bool {
    app.setting(&format!("research.{conversation_id}"))
        .ok()
        .flatten()
        .as_deref()
        == Some("1")
}

fn set_conversation_research(app: &App, conversation_id: &str, on: bool) {
    let _ = app.set_setting(
        &format!("research.{conversation_id}"),
        if on { "1" } else { "" },
    );
}

fn conversation_skills(app: &App, conversation_id: &str) -> Vec<String> {
    app.setting(&format!("skills.{conversation_id}"))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default()
}

fn set_conversation_skills(app: &App, conversation_id: &str, ids: &[String]) {
    let value = if ids.is_empty() {
        String::new()
    } else {
        serde_json::to_string(ids).unwrap_or_default()
    };
    let _ = app.set_setting(&format!("skills.{conversation_id}"), &value);
}

fn conversation_memory(app: &App, conversation_id: &str) -> bool {
    app.setting(&format!("memory.{conversation_id}"))
        .ok()
        .flatten()
        .as_deref()
        == Some("1")
}

fn set_conversation_memory(app: &App, conversation_id: &str, on: bool) {
    let _ = app.set_setting(
        &format!("memory.{conversation_id}"),
        if on { "1" } else { "" },
    );
}

fn turn_task(app: &App, conversation_id: &str, draft: &str) -> whelk_core::routing::RouterTask {
    if conversation_research(app, conversation_id) {
        whelk_core::routing::RouterTask::Research
    } else {
        whelk_core::task_heuristic::classify_task(draft.to_string()).task
    }
}

fn begin_chat_turn(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    task: whelk_core::routing::RouterTask,
) -> BeginTurn {
    let now = now_ms();
    let assistant_message_id = format!("m-{now}-a");
    let server = match app.server_for(conversation_id) {
        Ok(Some(server)) => server,
        Ok(None) => return BeginTurn::Blocked,
        Err(error) => {
            present_failure_in(transcript, &error.to_string());
            return BeginTurn::Blocked;
        }
    };
    if let Some(refusal) = app.send_refusal(&server) {
        present_failure_in(transcript, &refusal);
        return BeginTurn::Blocked;
    }

    let (conversation_model, _) = app.conversation_settings(conversation_id);
    let system_prompt = match effective_system_prompt(app, conversation_id) {
        Ok(prompt) => prompt,
        Err(error) => {
            present_failure_in(
                transcript,
                &format!("This chat's prompt could not be read ({error}), so nothing was sent."),
            );
            return BeginTurn::Blocked;
        }
    };
    let Some(model) = conversation_model
        .filter(|model| !model.trim().is_empty())
        .or_else(|| {
            if server.kind == crate::setup::KIND_WHELK_HUB {
                Some(whelk_core::routing::server_route_model(task))
            } else {
                server
                    .default_model
                    .clone()
                    .filter(|model| !model.trim().is_empty())
            }
        })
    else {
        present_failure_in(
            transcript,
            &format!(
                "{} has no model yet. Choose one with /model, or open Servers to add it.",
                server.name
            ),
        );
        return BeginTurn::NoModel(server.name);
    };
    let endpoint = server.base_url.clone();
    let dialect = server.dialect.clone();

    let Some(turn) = app.start_turn(conversation_id, &assistant_message_id, &model) else {
        return BeginTurn::Blocked;
    };

    let api_key = if server.has_api_key {
        match crate::key::server_key(&server.id) {
            Ok(key) => key,
            Err(error) => {
                app.finish_turn(conversation_id);
                present_failure_in(transcript, &error.to_string());
                return BeginTurn::Blocked;
            }
        }
    } else {
        None
    };

    BeginTurn::Start(ChatTurnStart {
        now,
        assistant_message_id,
        endpoint,
        dialect,
        model,
        system_prompt,
        api_key,
        turn,
    })
}

pub(crate) fn retry_last_turn(app: &Rc<App>, transcript: &gtk4::Box) {
    let Some(conversation_id) = panes::conversation_in(app, transcript) else {
        return;
    };
    if conversation_mode(app, &conversation_id) == SessionMode::Work {
        return;
    }
    app.retry_at.replace(None);
    let messages = folded_state(app, &conversation_id).messages;
    let roles = messages
        .iter()
        .map(|message| message.role.wire().to_string())
        .collect();
    let Some(plan) = whelk_core::retry::retry_plan(roles) else {
        return;
    };
    let supersedes = plan
        .supersedes
        .map(|index| messages[index as usize].id.0.clone());
    let history = history_from(&messages[..plan.keep as usize]);
    dismiss_notices_in(transcript);
    let draft = messages
        .iter()
        .rev()
        .find(|message| message.role == Role::User)
        .map(message_text)
        .unwrap_or_default();
    let task = turn_task(app, &conversation_id, &draft);
    let start = match begin_chat_turn(app, transcript, &conversation_id, task) {
        BeginTurn::Start(start) => start,
        _ => return,
    };
    stream_chat_turn(app, transcript, conversation_id, start, history, supersedes);
}

pub(crate) fn enable_connector_and_retry(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    connector_id: &str,
) {
    let Some(conversation_id) = panes::conversation_in(app, transcript) else {
        return;
    };
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(&conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        return;
    };
    let policy = app.team_policy();
    if !whelk_server_client::managed_policy::allows_connector(&policy, connector_id) {
        present_failure_in(
            transcript,
            &whelk_server_client::managed_policy::connectors_limited(
                &whelk_server_client::managed_policy::owner(&policy),
            ),
        );
        return;
    }
    if whelk_server_client::set_connector(
        &base,
        token.as_deref(),
        member.as_deref(),
        &session_id,
        connector_id,
        true,
    )
    .is_err()
    {
        return;
    }
    retry_armed_turn(app, transcript);
}

/// Retry a failed armed turn by re-prompting the session with the last user
/// message. An agent session is bound to one model, so there is no
/// continue-on-another-route; the agent attempts the task again.
pub(crate) fn retry_armed_turn(app: &Rc<App>, transcript: &gtk4::Box) {
    let Some(conversation_id) = panes::conversation_in(app, transcript) else {
        return;
    };
    let Some((base, token, member, session_id)) =
        app.armed.borrow().get(&conversation_id).map(|armed| {
            (
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        })
    else {
        return;
    };
    let messages = folded_state(app, &conversation_id).messages;
    let roles = messages
        .iter()
        .map(|message| message.role.wire().to_string())
        .collect();
    let Some(plan) = whelk_core::retry::retry_plan(roles) else {
        return;
    };
    let Some(last) = messages.get(plan.keep as usize - 1) else {
        return;
    };
    let text = message_text(last);
    if text.trim().is_empty() {
        return;
    }
    app.retry_at.replace(None);
    reattach(app, transcript, &conversation_id);
    dismiss_notices_in(transcript);
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::send_turn(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session_id,
            &text,
            &[],
            None,
        ));
    });
    let (app, transcript) = (app.clone(), transcript.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let Ok(answer) = receiver.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        if let Err(end) = answer {
            present_failure_in(&transcript, &whelk_server_client::sentence_for_end(&end));
        }
        render_transcript(&app, &transcript);
        gtk4::glib::ControlFlow::Break
    });
}

fn record_no_model_known(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    text: &str,
    mention_snapshots: Vec<whelk_core::event::ContextSnapshot>,
    server_name: &str,
) {
    let now = now_ms();
    let user_message_id = format!("m-{now}-u");
    let snapshots: Vec<whelk_core::event::ContextSnapshot> = mention_snapshots
        .into_iter()
        .map(|mut snapshot| {
            snapshot.message_id = whelk_core::event::MessageId::from(user_message_id.as_str());
            snapshot
        })
        .collect();
    let text = whelk_core::mention::prompt_with_mentions(text, &snapshots);
    let events = no_model_known_turn(&user_message_id, &text, snapshots, server_name);
    {
        let mut store = app.store.borrow_mut();
        let rows: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let payload = serde_json::to_string(event).ok()?;
                Some((event.type_tag().to_string(), payload))
            })
            .collect();
        let _ = store.append_batch(conversation_id, now, &rows);
    }
    render_transcript(app, transcript);
}

fn stream_chat_turn(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: String,
    start: ChatTurnStart,
    mut history: Vec<(String, String)>,
    supersedes: Option<String>,
) {
    let ChatTurnStart {
        assistant_message_id,
        endpoint,
        dialect,
        model,
        system_prompt,
        api_key,
        turn,
        ..
    } = start;
    if let Some(prompt) = system_prompt.filter(|prompt| !prompt.trim().is_empty()) {
        history.insert(0, ("system".to_string(), prompt));
    }

    let images: Vec<String> = match app.store.borrow().attachments_in(&conversation_id) {
        Ok(rows) => rows
            .iter()
            .filter(|row| row.kind == whelk_core::document::DocumentKind::Image.wire())
            .map(|row| {
                format!(
                    "data:{};base64,{}",
                    row.mime_type,
                    whelk_record::attachment::base64(&row.data)
                )
            })
            .collect(),
        Err(_) => Vec::new(),
    };

    let reasoning_effort = {
        let stored = app
            .store
            .borrow()
            .conversation_by_id(&conversation_id)
            .ok()
            .flatten()
            .and_then(|row| row.reasoning_effort);
        whelk_core::reasoning::effective_reasoning_effort(model.clone(), stored)
    };

    let (sender, receiver) = channel::<TurnUpdate>();
    {
        let turn = turn.clone();
        let conversation_id = conversation_id.clone();
        let turn_id = assistant_message_id.clone();
        std::thread::spawn(move || {
            run_turn(
                crate::chat::Turn {
                    endpoint,
                    api_key,
                    model,
                    messages: history,
                    images,
                    conversation_id,
                    dialect,
                    turn_id,
                    reasoning_effort,
                },
                sender,
                turn.decoder,
                turn.stop,
            );
        });
    }

    let app = app.clone();
    let transcript = transcript.clone();
    let mut woken = woken(receiver);
    glib::spawn_future_local(async move {
        loop {
            // Wait for one message, take everything queued behind it, then
            // draw once: an active stream used to wake the loop 25 times a
            // second whether or not a chunk had arrived.
            let mut arrived: Vec<String> = Vec::new();
            let mut finished = false;
            let mut next = woken.recv().await;
            if next.is_none() {
                finished = true;
            }
            while let Some(update) = next {
                match update {
                    TurnUpdate::Events(events) => match &supersedes {
                        Some(replaced) => arrived.extend(
                            events
                                .into_iter()
                                .map(|event| whelk_core::retry::stamp_supersedes(event, replaced)),
                        ),
                        None => arrived.extend(events),
                    },
                    TurnUpdate::Queued => {
                        clear_waiting(&transcript);
                        present_notice_in(
                            &transcript,
                            whelk_server_client::chat::queued_sentence(),
                        );
                    }
                    TurnUpdate::Reconnecting(attempt) => {
                        clear_waiting(&transcript);
                        present_notice_in(
                            &transcript,
                            &whelk_server_client::chat::reconnecting_sentence(attempt),
                        );
                    }
                    TurnUpdate::Answered(answer) => app.note_answer(&conversation_id, answer),
                    TurnUpdate::Done => finished = true,
                }
                next = woken.try_recv().ok();
            }
            let appended = !arrived.is_empty();
            append_events(&app, &conversation_id, arrived);
            if appended || finished {
                clear_waiting(&transcript);
            }
            if appended {
                redraw_transcripts(&app);
            }
            if finished {
                app.finish_turn(&conversation_id);
                if mark_first_answer(&app, &conversation_id) {
                    redraw_transcripts(&app);
                }
                let _ = transcript.activate_action("whelk.turn-state-changed", None);
                return;
            }
        }
    });
}

fn mark_first_answer(app: &Rc<App>, conversation_id: &str) -> bool {
    let cloud = app
        .answered
        .borrow()
        .get(conversation_id)
        .is_some_and(|answer| answer.cloud)
        || app
            .server_for(conversation_id)
            .ok()
            .flatten()
            .is_some_and(|server| crate::setup::is_cloud_server(&server));
    let Ok(events) = app.store.borrow().events(conversation_id) else {
        return false;
    };
    let timed = events
        .iter()
        .map(|event| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(event.timestamp),
            event_json: event.payload.clone(),
        })
        .collect();
    let Ok(state) =
        serde_json::from_str::<TranscriptState>(&whelk_core::projection::fold_event_log(timed))
    else {
        return false;
    };
    let stored = app.setting(crate::tuck::FIRST_ANSWER_KEY).ok().flatten();
    let Some(id) =
        whelk_core::first_answer::first_answer(stored.as_deref(), cloud, state.messages.last())
    else {
        return false;
    };
    app.set_setting(crate::tuck::FIRST_ANSWER_KEY, &id).is_ok()
}

fn append_events(app: &Rc<App>, conversation_id: &str, events: Vec<String>) {
    if events.is_empty() {
        return;
    }
    let rows: Vec<(String, String)> = events
        .into_iter()
        .map(|event| {
            let kind = serde_json::from_str::<serde_json::Value>(&event)
                .ok()
                .and_then(|value| {
                    value
                        .get("type")
                        .and_then(|kind| kind.as_str())
                        .map(String::from)
                })
                .unwrap_or_else(|| "unknown".to_string());
            (kind, event)
        })
        .collect();
    let _ = app
        .store
        .borrow_mut()
        .append_batch(conversation_id, now_ms(), &rows);
}

pub enum PresetImportFailure {
    Format(whelk_core::preset::PresetProblem),
    Store(crate::store::StoreError),
}

pub(crate) fn imported_preset(
    shared: whelk_core::preset::SharedPreset,
    arrived_as: whelk_core::preset::PresetOrigin,
    id: &str,
    now: i64,
) -> crate::store::Preset {
    let arriving = whelk_core::preset::repair_preset_stamp(shared.clone()).unwrap_or(shared);
    crate::store::Preset {
        id: id.to_string(),
        name: arriving.name,
        system_prompt: arriving.system_prompt,
        server_id: None,
        model_id: arriving.model_id,
        connector_ids: arriving.connector_ids,
        author: arriving.author,
        created_at: now,
        origin: Some(whelk_core::preset::preset_origin_wire(arrived_as)),
        fingerprint: arriving.fingerprint.clone(),
        signed_by: arriving.signed_by,
        signature: arriving.signature,
        exported_at: arriving
            .fingerprint
            .is_some()
            .then_some(arriving.exported_at),
    }
}

fn ends_with_this_turn(history: &[(String, String)], text: &str) -> bool {
    history
        .last()
        .is_some_and(|(role, content)| role == "user" && content == text)
}

fn effective_system_prompt(
    app: &Rc<App>,
    conversation_id: &str,
) -> Result<Option<String>, crate::store::StoreError> {
    app.store.borrow().system_prompt_for(conversation_id)
}

pub(crate) const FIRST_RUN_EXAMPLE: &str =
    "Explain what stays on this machine, and what leaves it.";

fn land_in_a_conversation(
    app: &Rc<App>,
    sidebar: &gtk4::ListBox,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    composer_state: &Rc<dyn Fn()>,
) {
    let existing = app.store.borrow().conversations().unwrap_or_default();
    let held = existing.len() as u32;
    if !whelk_core::composer::lands_in_a_conversation(true, held) {
        return;
    }
    let now = now_ms_public();
    let conversation = crate::store::Conversation {
        id: mint_id("conv"),
        title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
        created_at: now,
        updated_at: now,
        pinned: false,
        server_id: None,
        model_id: app
            .server()
            .ok()
            .flatten()
            .and_then(|row| row.default_model),
        system_prompt: None,
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    };
    if app
        .store
        .borrow()
        .create_conversation(&conversation)
        .is_err()
    {
        return;
    }
    *app.selected.borrow_mut() = Some(conversation.id.clone());
    reload_sidebar(app, sidebar);
    render_transcript(app, transcript);
    entry.set_text(FIRST_RUN_EXAMPLE);
    composer_state();
}

fn start_example_conversation(
    app: &Rc<App>,
    sidebar: &gtk4::ListBox,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    composer_state: &Rc<dyn Fn()>,
) {
    let now = now_ms();
    let conversation = Conversation {
        id: mint_id("conv"),
        title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
        created_at: now,
        updated_at: now,
        pinned: false,
        server_id: None,
        model_id: app
            .server()
            .ok()
            .flatten()
            .and_then(|row| row.default_model),
        system_prompt: None,
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    };
    if app
        .store
        .borrow()
        .create_conversation(&conversation)
        .is_err()
    {
        return;
    }
    *app.selected.borrow_mut() = Some(conversation.id.clone());
    reload_sidebar(app, sidebar);
    render_transcript(app, transcript);
    entry.set_text(FIRST_RUN_EXAMPLE);
    entry.grab_focus();
    composer_state();
}

pub(crate) fn backfill_missing_models(app: &Rc<App>) {
    for server in app.all_servers() {
        if server.kind == crate::setup::KIND_ON_DEVICE {
            continue;
        }
        if server.default_model.is_some() || !server.cached_models().is_empty() {
            continue;
        }
        refresh_models(app, &server);
    }
}

pub fn refresh_managed_policy(app: &Rc<App>) {
    if app.policy_fetch_busy.replace(true) {
        return;
    }
    let hubs: Vec<(String, Option<String>, Option<String>)> = app
        .hubs()
        .into_iter()
        .map(|server| {
            let member = server
                .has_api_key
                .then(|| crate::key::server_key(&server.id).ok().flatten())
                .flatten();
            let token = seat_aware(app, &server.id, member.clone());
            (server.base_url, token, member)
        })
        .collect();
    let (sender, receiver) = std::sync::mpsc::channel::<Vec<Option<String>>>();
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
    let app = app.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        let answers = match receiver.try_recv() {
            Ok(answers) => answers,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                app.policy_fetch_busy.set(false);
                return gtk4::glib::ControlFlow::Break;
            }
        };
        app.policy_fetch_busy.set(false);
        if let Ok(pruned) = app.adopt_managed_answers(answers, now_ms() / 1000) {
            after_prune(&app, &pruned);
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn after_prune(app: &Rc<App>, pruned: &[String]) {
    if pruned.is_empty() {
        return;
    }
    if app
        .selected
        .borrow()
        .as_ref()
        .is_some_and(|id| pruned.contains(id))
    {
        app.selected.replace(None);
    }
    if let Some(sidebar) = app.sidebar.borrow().clone() {
        reload_sidebar(app, &sidebar);
    }
    redraw_transcripts(app);
}

pub fn refresh_models(app: &Rc<App>, server: &crate::store::Server) {
    if server.kind == crate::setup::KIND_WHELK_HUB {
        refresh_managed_policy(app);
    }
    let (id, base_url) = (server.id.clone(), server.base_url.clone());
    let token = server
        .has_api_key
        .then(|| crate::key::server_key(&id).ok().flatten())
        .flatten();
    let (sender, receiver) = std::sync::mpsc::channel::<Vec<String>>();
    std::thread::spawn(move || {
        let _ = sender.send(crate::models::fetch(&base_url, token.as_deref()));
    });
    let app = app.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let found = match receiver.try_recv() {
            Ok(found) => found,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
        };
        if !found.is_empty() {
            let store = app.store.borrow();
            if let Ok(Some(mut row)) = store.server_by_id(&id) {
                let first = found.first().cloned();
                let changed = row.cached_models() != found || row.default_model.is_none();
                if row.cached_models() != found {
                    row.set_cached_models(&found);
                }
                // A server with no chosen model gets the first it lists, so the
                // first send after first run does not go out with "model": "".
                if row.default_model.is_none() {
                    row.default_model = first;
                }
                if changed {
                    let _ = store.upsert_server(&row);
                }
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn resolve_against_grants(
    grants: &[whelk_record::store::MentionGrant],
    named: &str,
    target: &str,
) -> Option<whelk_core::event::ContextSnapshot> {
    let grant = grants.iter().find(|grant| grant.name == named)?;
    let under = whelk_core::mention::mention_under_grant(target.to_string(), named.to_string());
    let mut snapshot =
        whelk_core::mention::resolve_local(std::path::Path::new(&grant.token), "", &under).ok()?;
    snapshot.mention = target.to_string();
    Some(snapshot)
}

fn resolve_mentions(
    app: &Rc<App>,
    conversation_id: &str,
    text: &str,
) -> Vec<whelk_core::event::ContextSnapshot> {
    let mentions = whelk_core::mention::parse_mentions(text.to_string());
    if mentions.is_empty() {
        return Vec::new();
    }
    let grants = app.store.borrow().mention_grants().unwrap_or_default();
    let names: Vec<String> = grants.iter().map(|grant| grant.name.clone()).collect();
    let armed = Some(conversation_id).and_then(|id| {
        app.armed.borrow().get(id).map(|it| {
            (
                it.base_url.clone(),
                it.token.clone(),
                it.member.clone(),
                it.session_id.clone(),
            )
        })
    });

    let mut snapshots = Vec::new();
    for mention in mentions {
        let target = mention.target.clone();
        if target.is_empty() {
            continue;
        }
        match whelk_core::mention::mention_grant_named(target.clone(), names.clone()) {
            Some(named) => {
                if let Some(snapshot) = resolve_against_grants(&grants, &named, &target) {
                    snapshots.push(snapshot);
                }
            }
            None => {
                let Some((base, token, member, session_id)) = armed.as_ref() else {
                    continue;
                };
                if let Ok(snapshot) = whelk_server_client::resolve_mention(
                    base,
                    token.as_deref(),
                    member.as_deref(),
                    session_id,
                    "",
                    &target,
                ) {
                    snapshots.push(snapshot);
                }
            }
        }
    }
    snapshots
}

fn mention_badge(snapshot: &whelk_core::event::ContextSnapshot) -> gtk4::Label {
    let limit = snapshot_limit_sentence(snapshot.limit);
    let text = if limit.is_empty() {
        format!("@{} · {} file(s)", snapshot.mention, snapshot.files.len())
    } else {
        format!(
            "@{} · {} file(s) · {limit}",
            snapshot.mention,
            snapshot.files.len()
        )
    };
    let label = gtk4::Label::new(Some(&text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("metadata");
    label
}

fn snapshot_limit_sentence(limit: whelk_core::event::SnapshotLimit) -> String {
    use whelk_core::event::SnapshotLimit as Limit;
    match limit {
        Limit::None => "",
        Limit::Bytes => "truncated: larger than one mention may carry",
        Limit::Files => "truncated: more files than one mention may carry",
        Limit::Binary => "some files left out because they are not text",
        Limit::Excluded => "some folders left out, such as version-control directories",
        Limit::Unknown => "some of the folder was left out",
    }
    .to_string()
}

fn run_folder_command(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    action: whelk_core::composer::FolderAction,
) {
    use whelk_core::composer::FolderAction as Action;
    let store = app.store.borrow();
    let sentence = match action {
        Action::List => match store.mention_grants() {
            Ok(grants) if grants.is_empty() => {
                "No folders yet. /folder add <path> lets @ reach one.".to_string()
            }
            Ok(grants) => {
                let names: Vec<String> = grants
                    .iter()
                    .map(|grant| format!("@{} ({})", grant.name, grant.token))
                    .collect();
                format!("@ can reach: {}", names.join(", "))
            }
            Err(error) => format!("The record could not be read: {error}"),
        },
        Action::Add { path } if path.is_empty() => {
            "/folder add needs a path. This client reads the filesystem directly.".to_string()
        }
        Action::Add { path } => {
            let home = std::env::var("HOME").ok();
            let expanded = std::path::PathBuf::from(whelk_core::typed_path::expand_home(
                &path,
                home.as_deref(),
            ));
            match expanded.canonicalize() {
                Err(error) => format!("{path} could not be opened: {error}"),
                Ok(root) if !root.is_dir() => {
                    format!("{path} is a file. A folder is what @ reaches.")
                }
                Ok(root) => {
                    let name = root
                        .file_name()
                        .map(|it| it.to_string_lossy().into_owned())
                        .unwrap_or_else(|| root.display().to_string());
                    let token = root.display().to_string();
                    let held = store.mention_grants().unwrap_or_default();
                    if held
                        .iter()
                        .any(|grant| grant.name == name && grant.token != token)
                    {
                        format!(
                            "@{name} already names another folder. \
                             Rename one of them, or forget the first."
                        )
                    } else {
                        let grant = whelk_record::store::MentionGrant {
                            id: format!("grant-{}", now_ms_public()),
                            name: name.clone(),
                            token,
                            granted_at: now_ms_public() / 1000,
                        };
                        match store.add_mention_grant(&grant) {
                            Ok(()) => format!("@{name} now reaches {}.", root.display()),
                            Err(error) => format!("The grant was not saved: {error}"),
                        }
                    }
                }
            }
        }
        Action::Forget { name } => {
            let held = store.mention_grants().unwrap_or_default();
            match held.iter().find(|grant| grant.name == name) {
                None => format!("@{name} is not a folder this device may reach."),
                Some(grant) => match store.remove_mention_grant(&grant.id) {
                    Ok(()) => format!("@{name} no longer reaches anything."),
                    Err(error) => format!("The grant was not removed: {error}"),
                },
            }
        }
    };
    drop(store);
    entry.set_text("");
    present_notice_in(transcript, &sentence);
}

fn command_refusal_sentence(
    refusal: whelk_core::composer::CommandRefusal,
    args: &[String],
) -> String {
    use whelk_core::composer::CommandRefusal as Refusal;
    let first = args.first().map(String::as_str).unwrap_or("");
    match refusal {
        Refusal::UnknownCommand => {
            format!(
                "There is no /{first} command. \
                 There are /loop, /stop, /model, /spend, /folder and /net."
            )
        }
        Refusal::UnknownNetAction => {
            format!("/net has no {first}. It takes status, join, leave and open.")
        }
        Refusal::UnknownFlag => {
            format!("/loop has no --{first}. It takes --iterations, --until and --spend.")
        }
        Refusal::FlagNeedsValue => format!("--{first} needs a value after it."),
        Refusal::IterationsOutOfRange => {
            let maximum = args.get(1).map(String::as_str).unwrap_or("");
            format!("--iterations takes a whole number from 1 to {maximum}.")
        }
        Refusal::SpendNotAnAmount => {
            format!("--spend takes an amount like 2.50, not \"{first}\".")
        }
        Refusal::PromptRequired => "/loop needs something to do, after any flags.".to_string(),
        Refusal::UnclosedQuote => {
            format!("--{first} has an opening quote and no closing one.")
        }
        Refusal::TakesNoArguments => format!("/{first} takes nothing after it."),
        Refusal::ModelRequired => {
            "/model needs the id of a model, as the picker shows it.".to_string()
        }
        Refusal::FolderNameRequired => {
            "/folder forget needs the name of a folder, as /folder lists it.".to_string()
        }
        Refusal::UnknownFolderAction => {
            format!("/folder has no {first}. It takes add, list and forget.")
        }
    }
}

fn armed_for_command(
    app: &Rc<App>,
    conversation_id: &str,
) -> Result<(String, Option<String>, Option<String>, String), String> {
    let armed = app.armed.borrow();
    let session = armed.get(conversation_id).ok_or_else(|| {
        "That needs a workspace. Add one here first, and the agent runs on your server.".to_string()
    })?;
    Ok((
        session.base_url.clone(),
        session.token.clone(),
        session.member.clone(),
        session.session_id.clone(),
    ))
}

fn run_hub_command(
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    work: impl FnOnce() -> (String, bool) + Send + 'static,
) {
    let (sender, receiver) = std::sync::mpsc::channel::<(String, bool)>();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    let transcript = transcript.clone();
    let entry = entry.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let (sentence, acted) = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
        };
        if acted {
            entry.set_text("");
        }
        present_notice_in(&transcript, &sentence);
        gtk4::glib::ControlFlow::Break
    });
}

fn run_loop_command(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    conversation_id: &str,
    command: whelk_core::composer::LoopCommand,
) {
    let (base, token, member, session) = match armed_for_command(app, conversation_id) {
        Ok(armed) => armed,
        Err(sentence) => return present_notice_in(transcript, &sentence),
    };
    run_hub_command(
        transcript,
        entry,
        move || match whelk_server_client::arm_loop(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session,
            &command.prompt,
            command.max_iterations,
            command.done_marker.as_deref(),
            Some(command.max_spend_micros),
        ) {
            Ok(()) => (loop_armed_sentence(&command), true),
            Err(end) => (whelk_server_client::sentence_for_end(&end), false),
        },
    );
}

fn loop_armed_sentence(command: &whelk_core::composer::LoopCommand) -> String {
    if command.max_spend_micros == 0 {
        return format!(
            "Loop set for {} turns. No paid calls.",
            command.max_iterations
        );
    }
    format!(
        "Loop set for {} turns, up to {} in paid calls.",
        command.max_iterations,
        whelk_core::spend::spend_label(command.max_spend_micros)
    )
}

fn run_stop_command(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    conversation_id: &str,
) {
    let (base, token, member, session) = match armed_for_command(app, conversation_id) {
        Ok(armed) => armed,
        Err(sentence) => return present_notice_in(transcript, &sentence),
    };
    run_hub_command(
        transcript,
        entry,
        move || match whelk_server_client::stop_loop(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session,
        ) {
            Ok(true) => ("Loop stopped.".to_string(), true),
            Ok(false) => ("No loop is running on this chat.".to_string(), false),
            Err(end) => (whelk_server_client::sentence_for_end(&end), false),
        },
    );
}

fn run_spend_command(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str) {
    let (base, token, member, session) = match armed_for_command(app, conversation_id) {
        Ok(armed) => armed,
        Err(sentence) => return present_notice_in(transcript, &sentence),
    };
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let _ = sender.send(
            match whelk_server_client::loop_status(
                &base,
                token.as_deref(),
                member.as_deref(),
                &session,
            ) {
                Ok(status) => spend_sentence(&status),
                Err(end) => whelk_server_client::sentence_for_end(&end),
            },
        );
    });
    let transcript = transcript.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let sentence = match receiver.try_recv() {
            Ok(sentence) => sentence,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
        };
        present_notice_in(&transcript, &sentence);
        gtk4::glib::ControlFlow::Break
    });
}

fn spend_sentence(status: &whelk_server_client::LoopStatus) -> String {
    let Some(row) = whelk_core::spend::hub_spend_row(
        status.spent_micros,
        status.active,
        status.spend_cap_micros,
        status.loop_spent_micros,
    ) else {
        return "This server does not report what a session has spent.".to_string();
    };
    let (Some(cap), Some(used)) = (row.loop_cap.as_deref(), row.loop_used.as_deref()) else {
        return format!("{} spent this session.", row.spent);
    };
    format!(
        "{} spent this session. Loop cap {cap}, {used} used.",
        row.spent
    )
}

fn set_conversation_effort(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    conversation_id: &str,
    level: &str,
) {
    let Some(effort) = whelk_core::reasoning::reasoning_effort_from_wire(level.to_string()) else {
        return present_notice_in(transcript, "Effort needs a level: low, medium or high.");
    };
    let wire = whelk_core::reasoning::reasoning_effort_openai(effort);
    match app
        .store
        .borrow()
        .set_reasoning_effort(conversation_id, Some(&wire))
    {
        Ok(true) => {
            entry.set_text("");
            present_notice_in(transcript, &format!("This chat now uses {wire} effort."));
        }
        Ok(false) => present_notice_in(transcript, "That chat is no longer in the record."),
        Err(error) => present_notice_in(transcript, &error.to_string()),
    }
}

fn switch_model(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    entry: &crate::composer::Composer,
    conversation_id: &str,
    model: &str,
) {
    if let Ok((base, token, member, session)) = armed_for_command(app, conversation_id) {
        let model = model.to_string();
        return run_hub_command(transcript, entry, move || {
            match whelk_server_client::set_session_model(
                &base,
                token.as_deref(),
                member.as_deref(),
                &session,
                &model,
            ) {
                Ok(()) => (format!("The next turn of this session uses {model}."), true),
                Err(end) => (whelk_server_client::sentence_for_end(&end), false),
            }
        });
    }
    let server = match app.server_for(conversation_id) {
        Ok(Some(server)) => server,
        Ok(None) => {
            return present_notice_action_in(
                transcript,
                "Add a server in Settings before chatting.",
                NoticeAction::AddServer,
                app,
            )
        }
        Err(error) => return present_notice_in(transcript, &error.to_string()),
    };
    if !server.cached_models().is_empty() && !server.cached_models().iter().any(|id| id == model) {
        return present_notice_in(
            transcript,
            &format!("{} does not offer {model}.", server.name),
        );
    }
    match app
        .store
        .borrow()
        .set_conversation_model(conversation_id, model)
    {
        Ok(true) => {
            entry.set_text("");
            present_notice_in(transcript, &format!("This chat now uses {model}."));
        }
        Ok(false) => present_notice_in(transcript, "That chat is no longer in the record."),
        Err(error) => present_notice_in(transcript, &error.to_string()),
    }
}

fn folded_state(app: &App, conversation_id: &str) -> TranscriptState {
    let Ok(events) = app.store.borrow().events(conversation_id) else {
        return TranscriptState::default();
    };
    let timed: Vec<whelk_core::projection::TimedEvent> = events
        .iter()
        .map(|event| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(event.timestamp),
            event_json: event.payload.clone(),
        })
        .collect();
    let folded = whelk_core::projection::fold_event_log(timed);
    serde_json::from_str::<TranscriptState>(&folded).unwrap_or_default()
}

fn history_for(app: &Rc<App>, conversation_id: &str) -> Vec<(String, String)> {
    history_from(&folded_state(app, conversation_id).messages)
}

fn history_from(messages: &[TranscriptMessage]) -> Vec<(String, String)> {
    messages
        .iter()
        .filter_map(|message| {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
                Role::Tool | Role::Unknown => return None,
            };
            let text = message_text(message);
            (!text.trim().is_empty()).then(|| (role.to_string(), text))
        })
        .collect()
}

pub fn now_ms_public() -> i64 {
    now_ms()
}

pub fn mint_server_id() -> String {
    mint_id("srv")
}

pub fn mint_id(prefix: &str) -> String {
    whelk_record::mint_id(prefix)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn user_turn(message_id: &str, text: &str) -> Vec<SessionEvent> {
    let id = MessageId::from(message_id);
    vec![
        SessionEvent::MessageStart(MessageStart {
            message_id: id.clone(),
            role: Role::User,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }),
        SessionEvent::MessageDelta(MessageDelta {
            message_id: id.clone(),
            channel: Channel::Text,
            text: text.to_string(),
            output_tokens: None,
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: id,
            stop_reason: StopReason::Natural,
            usage: None,
        }),
    ]
}

pub fn no_model_known_turn(
    message_id: &str,
    text: &str,
    snapshots: Vec<whelk_core::event::ContextSnapshot>,
    server_name: &str,
) -> Vec<SessionEvent> {
    let mut events = user_turn(message_id, text);
    events.extend(snapshots.into_iter().map(SessionEvent::ContextSnapshot));
    let mut args = std::collections::BTreeMap::new();
    args.insert("server".to_string(), server_name.to_string());
    let message =
        whelk_core::event::sentence_with_args(whelk_core::event::ErrorReason::NoModelKnown, &args)
            .unwrap_or_default();
    events.push(SessionEvent::Error(whelk_core::event::SessionError {
        code: whelk_core::event::ErrorCode::Unknown,
        message,
        underlying: None,
        message_id: None,
        retry_after: None,
        message_key: Some(whelk_core::event::ErrorReason::NoModelKnown),
        message_args: Some(args),
    }));
    events.push(SessionEvent::Done);
    events
}

pub fn assistant_turn_for_test(message_id: &str, chunks: &[&str]) -> Vec<SessionEvent> {
    let id = MessageId::from(message_id);
    let mut events = vec![SessionEvent::MessageStart(MessageStart {
        message_id: id.clone(),
        role: Role::Assistant,
        model: Some("test-model".to_string()),
        server: None,
        supersedes: None,
        access: None,
    })];
    for chunk in chunks {
        events.push(SessionEvent::MessageDelta(MessageDelta {
            message_id: id.clone(),
            channel: Channel::Text,
            text: (*chunk).to_string(),
            output_tokens: None,
        }));
    }
    events.push(SessionEvent::MessageEnd(MessageEnd {
        message_id: id,
        stop_reason: StopReason::Natural,
        usage: None,
    }));
    events
}

/// The kind of a roster row, in the words the other clients use.
fn kind_word(kind: &str) -> &'static str {
    if kind == crate::setup::KIND_WHELK_HUB {
        "Whelk Server"
    } else if kind == crate::setup::KIND_ACP_DSH {
        "DeepSeek Harness"
    } else if crate::store::is_chat_backend(kind) {
        "Chat server"
    } else {
        "Agent server"
    }
}

fn present_servers(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    gate: impl Fn() + Clone + 'static,
) {
    let dialog = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Servers")
        .default_width(480)
        .default_height(520)
        .build();

    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let name = gtk4::Entry::new();
    name.set_placeholder_text(Some("Name, for example Workstation"));
    let address = gtk4::Entry::new();
    address.set_placeholder_text(Some("http://workstation:1234/v1"));
    let model = gtk4::Entry::new();
    model.set_placeholder_text(Some("Model id, as the server lists it"));

    let api_key = gtk4::PasswordEntry::new();
    api_key.set_show_peek_icon(true);
    api_key.set_placeholder_text(Some(
        "API key or Whelk Server token, if the server needs one",
    ));
    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    let save = gtk4::Button::with_label("Add");
    save.add_css_class("whelk-send");
    save.set_sensitive(false);

    let editing: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let found_dialect: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));

    {
        let (save, found_dialect) = (save.clone(), found_dialect.clone());
        address.connect_changed(move |entry| {
            save.set_sensitive(!entry.text().trim().is_empty());
            found_dialect.borrow_mut().clear();
        });
    }

    let locked = app.team_policy().lock_servers;
    let redraw: Rc<dyn Fn()> = {
        let (app, list, name, address, model, save, editing, failure) = (
            app.clone(),
            list.clone(),
            name.clone(),
            address.clone(),
            model.clone(),
            save.clone(),
            editing.clone(),
            failure.clone(),
        );
        let gate = gate.clone();
        let api_key = api_key.clone();
        Rc::new(move || {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let servers = match app.store.borrow().servers() {
                Ok(servers) => servers,
                Err(error) => {
                    failure.set_text(&error.to_string());
                    return;
                }
            };
            for server in servers {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("whelk-row");
                let default = app
                    .server()
                    .ok()
                    .flatten()
                    .is_some_and(|row| row.id == server.id);
                let label = gtk4::Label::new(Some(&format!(
                    "{}  {}  {}{}",
                    server.name,
                    kind_word(&server.kind),
                    server.base_url,
                    if default {
                        "  · new chats use this"
                    } else {
                        ""
                    }
                )));
                label.add_css_class("whelk-meta");
                label.set_xalign(0.0);
                label.set_hexpand(true);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);

                let edit = gtk4::Button::with_label("Edit");
                {
                    let (name, address, model, save, editing, server, api_key) = (
                        name.clone(),
                        address.clone(),
                        model.clone(),
                        save.clone(),
                        editing.clone(),
                        server.clone(),
                        api_key.clone(),
                    );
                    edit.connect_clicked(move |_| {
                        name.set_text(&server.name);
                        address.set_text(&server.base_url);
                        model.set_text(server.default_model.as_deref().unwrap_or_default());
                        api_key.set_text("");
                        *editing.borrow_mut() = Some(server.id.clone());
                        save.set_label("Save");
                    });
                }

                let remove = gtk4::Button::with_label("Remove");
                {
                    let app = app.clone();
                    let id = server.id.clone();
                    let failure = failure.clone();
                    remove.connect_clicked(move |button| {
                        if let Err(error) = app.store.borrow().remove_server(&id) {
                            failure.set_text(&error.to_string());
                            return;
                        }
                        if let Err(error) = crate::key::forget_server_key(&id) {
                            failure.set_text(&format!(
                                "The server was removed and its key is still in your keyring. \
                                 ({error})"
                            ));
                        }
                        if let Some(parent) = button.parent().and_then(|row| row.parent()) {
                            parent.activate_action("whelk.roster-changed", None).ok();
                        }
                    });
                }

                row.append(&label);
                if !locked {
                    row.append(&edit);
                    row.append(&remove);
                }
                list.append(&row);
            }
            gate();
        })
    };
    redraw();

    {
        let (app, name, address, model, failure, editing, save) = (
            app.clone(),
            name.clone(),
            address.clone(),
            model.clone(),
            failure.clone(),
            editing.clone(),
            save.clone(),
        );
        let redraw = redraw.clone();
        let found_dialect = found_dialect.clone();
        let api_key = api_key.clone();
        save.clone().connect_clicked(move |_| {
            let Some(base_url) = usable_address(&address.text()) else {
                failure.set_text(
                    "That address is not one Whelk can reach. It needs a scheme and a host, like http://workstation:1234/v1.",
                );
                return;
            };
            failure.set_text("");
            let typed_name = name.text().trim().to_string();
            let typed_model = model.text().trim().to_string();
            let id = editing
                .borrow()
                .clone()
                .unwrap_or_else(mint_server_id);
            let typed_key = api_key.text().trim().to_string();
            let existing = match app.store.borrow().server_by_id(&id) {
                Ok(row) => row,
                Err(error) => {
                    failure.set_text(&error.to_string());
                    return;
                }
            };
            let held_key = existing.as_ref().is_some_and(|row| row.has_api_key);
            let existing_kind = existing.as_ref().map(|row| row.kind.clone());
            let existing_dialect = existing.as_ref().map(|row| row.dialect.clone());
            let existing_created = existing.as_ref().map(|row| row.created_at);
            let existing_workspace = existing.as_ref().and_then(|row| row.workspace.clone());
            let existing_models = existing
                .as_ref()
                .and_then(|row| row.cached_models_json.clone());
            let existing_shared = existing.as_ref().and_then(|row| row.shared_from.clone());
            let server = crate::store::Server {
                id,
                name: if typed_name.is_empty() {
                    base_url.clone()
                } else {
                    typed_name
                },
                base_url,
                // An edit keeps the row's kind, its dialect when the address did
                // not change, and its place in the roster: renaming a server
                // must not demote a Whelk Server or make it the newest row.
                kind: existing_kind.unwrap_or_else(|| crate::setup::KIND_OPENAI_COMPAT.to_string()),
                dialect: {
                    let found = found_dialect.borrow();
                    if !found.trim().is_empty() {
                        found.clone()
                    } else {
                        existing_dialect.unwrap_or_else(|| "generic".to_string())
                    }
                },
                default_model: (!typed_model.is_empty()).then_some(typed_model),
                has_api_key: held_key || !typed_key.is_empty(),
                created_at: existing_created.unwrap_or_else(now_ms),
                workspace: existing_workspace,
                cached_models_json: existing_models,
                shared_from: existing_shared,
            };

            if !typed_key.is_empty() {
                if let Err(error) = crate::key::store_server_key(&server.id, &typed_key) {
                    failure.set_text(&error.to_string());
                    return;
                }
            }
            if let Err(error) = app.store.borrow().upsert_server(&server) {
                failure.set_text(&error.to_string());
                return;
            }

            refresh_models(&app, &server);

            name.set_text("");
            address.set_text("");
            model.set_text("");
            api_key.set_text("");
            *editing.borrow_mut() = None;
            save.set_label("Add");
            redraw();
        });
    }

    {
        let redraw = redraw.clone();
        let group = gtk4::gio::SimpleActionGroup::new();
        let action = gtk4::gio::SimpleAction::new("roster-changed", None);
        action.connect_activate(move |_, _| redraw());
        group.add_action(&action);
        dialog.insert_action_group("whelk", Some(&group));
    }

    let note = gtk4::Label::new(Some(
        "The address is an OpenAI-compatible endpoint on a machine you run. Whelk talks to it and to nothing else.",
    ));
    note.add_css_class("whelk-meta");
    note.set_wrap(true);
    note.set_xalign(0.0);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&list));
    scroll.set_vexpand(true);

    let fields = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    fields.set_margin_top(14);
    fields.set_margin_bottom(18);
    fields.set_margin_start(20);
    fields.set_margin_end(20);
    for widget in [
        name.upcast_ref::<gtk4::Widget>(),
        address.upcast_ref(),
        model.upcast_ref(),
        api_key.upcast_ref(),
    ] {
        fields.append(widget);
    }
    {
        let (address, found_dialect) = (address.clone(), found_dialect.clone());
        fields.append(&discovery_row(
            move |candidate: &crate::discovery::Candidate| {
                address.set_text(&candidate.base_url);
                *found_dialect.borrow_mut() = candidate.kind.clone();
            },
        ));
    }

    fields.append(&note);
    fields.append(&failure);
    fields.append(&save);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.add_css_class("whelk-content");
    layout.append(&adw::HeaderBar::new());

    let policy = app.team_policy();
    let managed_by = app.servers_managed_by();
    if locked {
        let who = policy.set_by.as_deref().unwrap_or("").trim().to_string();
        let notice = gtk4::Label::new(Some(&if let Some(org) = managed_by {
            whelk_server_client::managed_policy::servers_locked(&org)
        } else if who.is_empty() {
            "Your team's servers were set by a pairing code, so they can't be changed here. This \
             is a shared setting rather than a lock: it keeps everyone pointed at the same \
             machines."
                .to_string()
        } else {
            format!(
                "{who} set your team's servers, so they can't be changed here. This is a shared \
                 setting rather than a lock: it keeps everyone pointed at the same machines."
            )
        }));
        notice.add_css_class("whelk-meta");
        notice.set_wrap(true);
        notice.set_xalign(0.0);
        notice.set_wrap(true);
        notice.set_margin_start(12);
        notice.set_margin_end(12);
        notice.set_margin_bottom(8);
        layout.append(&notice);
        layout.append(&scroll);
    } else {
        layout.append(&scroll);
        layout.append(&fields);
    }
    dialog.set_content(Some(&layout));
    dialog.present();
}

fn discovery_row(picked: impl Fn(&crate::discovery::Candidate) + 'static) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let scan = gtk4::Button::with_label("Scan for local servers");
    scan.set_halign(gtk4::Align::Start);
    row.append(&scan);

    let results = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    row.append(&results);

    let picked = Rc::new(picked);
    scan.connect_clicked({
        let (results, scan, picked) = (results.clone(), scan.clone(), picked.clone());
        move |_| {
            while let Some(child) = results.first_child() {
                results.remove(&child);
            }
            scan.set_sensitive(false);
            scan.set_label("Scanning…");

            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(crate::discovery::sweep(
                    crate::discovery::THIS_MACHINE,
                    &crate::discovery::http_probe,
                    &crate::discovery::http_identity,
                ));
            });

            let (results, scan, picked) = (results.clone(), scan.clone(), picked.clone());
            glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                let found = match receiver.try_recv() {
                    Ok(found) => found,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return glib::ControlFlow::Continue
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        scan.set_sensitive(true);
                        scan.set_label("Scan for local servers");
                        return glib::ControlFlow::Break;
                    }
                };
                scan.set_sensitive(true);
                scan.set_label("Scan for local servers");

                if found.is_empty() {
                    let none = gtk4::Label::new(Some(
                        "No server answered on this machine. Type an address, or start your \
                         server and scan again.",
                    ));
                    none.add_css_class("whelk-prose");
                    none.set_xalign(0.0);
                    none.set_wrap(true);
                    results.append(&none);
                    return glib::ControlFlow::Break;
                }

                for candidate in found {
                    let button = gtk4::Button::with_label(&candidate.name);
                    button.add_css_class("whelk-row");
                    button.set_halign(gtk4::Align::Start);
                    let picked = picked.clone();
                    button.connect_clicked(move |_| picked(&candidate));
                    results.append(&button);
                }
                glib::ControlFlow::Break
            });
        }
    });
    row
}

pub fn usable_address(typed: &str) -> Option<String> {
    crate::address::usable(typed)
}

#[cfg(test)]
mod tests {
    use whelk_core::event::SessionEvent;

    fn error_with(
        key: whelk_core::event::ErrorReason,
        args: &[(&str, &str)],
    ) -> whelk_core::event::SessionError {
        let args = args
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        whelk_core::event::SessionError {
            code: whelk_core::event::ErrorCode::Unknown,
            message: String::new(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: Some(key),
            message_args: Some(args),
        }
    }

    #[test]
    fn a_connector_off_error_offers_the_named_connector() {
        let error = error_with(
            whelk_core::event::ErrorReason::ConnectorOff,
            &[("connector", "weather"), ("name", "Weather")],
        );
        assert_eq!(
            super::off_connector_offer(&error),
            Some(("weather".to_string(), "Weather".to_string()))
        );
    }

    #[test]
    fn another_turn_error_offers_no_connector() {
        let error = error_with(
            whelk_core::event::ErrorReason::NoModelKnown,
            &[("server", "mac-studio")],
        );
        assert_eq!(super::off_connector_offer(&error), None);
    }

    #[test]
    fn the_first_run_lands_and_seeds_the_example_prompt() {
        assert!(
            whelk_core::composer::lands_in_a_conversation(true, 0),
            "a configured first run with no conversation held lands in one"
        );
        assert_eq!(
            super::FIRST_RUN_EXAMPLE,
            "Explain what stays on this machine, and what leaves it.",
            "both landing paths seed this exact prompt into the composer, not an empty chat"
        );
    }

    #[test]
    fn a_no_model_turn_keeps_the_message_and_records_the_reason() {
        let events =
            super::no_model_known_turn("m-1-u", "where do i start?", Vec::new(), "mac-studio");
        let user_text = events.iter().find_map(|event| match event {
            SessionEvent::MessageDelta(delta) => Some(delta.text.clone()),
            _ => None,
        });
        assert_eq!(user_text.as_deref(), Some("where do i start?"));
        let error = events
            .iter()
            .find_map(|event| match event {
                SessionEvent::Error(error) => Some(error),
                _ => None,
            })
            .expect("a no-model turn records an error");
        assert_eq!(
            error.message_key,
            Some(whelk_core::event::ErrorReason::NoModelKnown)
        );
        assert_eq!(
            error
                .message_args
                .as_ref()
                .and_then(|args| args.get("server")),
            Some(&"mac-studio".to_string())
        );
        assert!(error.message.contains("mac-studio"), "{}", error.message);
        assert!(matches!(events.last(), Some(SessionEvent::Done)));
    }

    #[test]
    fn a_link_opens_a_place_and_never_sends_or_arms() {
        let whole = include_str!("window.rs");
        let start = whole.find("impl LinkTargets").expect("the link targets");
        let end = start + whole[start..].find("\nfn ").expect("the next function");
        let source = &whole[start..end];
        for forbidden in [
            "send_message(",
            "arm_with(",
            "auto_arm_new_conversation(",
            "set_setting(",
        ] {
            assert!(!source.contains(forbidden), "a link calls {forbidden}");
        }
    }

    #[test]
    fn a_reconnect_says_when_it_tries_again_and_that_the_session_stays() {
        let sentence = super::reconnecting_sentence(2, 1_200);
        assert!(sentence.contains("in 2 s"), "{sentence}");
        assert!(sentence.contains("try 3"), "{sentence}");
        assert!(sentence.contains("keeps the session"), "{sentence}");
    }

    fn server_of_kind(kind: &str) -> crate::store::Server {
        crate::store::Server {
            id: "s1".into(),
            name: "Anthropic".into(),
            base_url: "https://api.example.test".into(),
            kind: kind.into(),
            dialect: String::new(),
            default_model: None,
            has_api_key: true,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 0,
        }
    }

    #[test]
    fn automatic_routing_prefers_whelk_server_then_a_runtime_then_cloud() {
        let row = |id: &str, kind: &str| crate::store::Server {
            id: id.into(),
            ..server_of_kind(kind)
        };
        let roster = vec![
            row("cloud", crate::setup::KIND_ANTHROPIC),
            row("agent", crate::setup::KIND_ACP_DSH),
            row("runtime", crate::setup::KIND_OPENAI_COMPAT),
            row("server", crate::setup::KIND_WHELK_HUB),
        ];
        let picked = |servers: &[crate::store::Server]| {
            super::automatic_server(servers.to_vec()).map(|server| server.id)
        };
        assert_eq!(picked(&roster).as_deref(), Some("server"));
        assert_eq!(picked(&roster[..3]).as_deref(), Some("runtime"));
        assert_eq!(picked(&roster[..2]).as_deref(), Some("cloud"));
        assert_eq!(
            picked(&roster[1..2]),
            None,
            "an agent is not a chat backend"
        );
    }

    #[test]
    fn delete_names_the_copies_sync_keeps() {
        let alone = super::delete_body(false);
        assert!(alone.ends_with("There is no undo."));
        assert!(!alone.contains("keeps no copy"));
        let synced = super::delete_body(true);
        assert!(synced.contains("your server and your other devices keep the copies"));
    }

    #[test]
    fn a_connector_says_what_it_may_reach_and_claims_nothing_unstated() {
        let mut connector = whelk_server_client::Connector {
            id: "markets".to_string(),
            display_name: "Exchange rates".to_string(),
            badged: true,
            egress: whelk_core::connector_egress::ConnectorEgress::Declared {
                hosts: vec!["api.frankfurter.dev".to_string()],
            },
            enabled: false,
            auth: "not_required".to_string(),
            cost_micros: None,
            access: None,
        };
        assert_eq!(
            super::connector_reach(&connector).as_deref(),
            Some("Reaches api.frankfurter.dev. Whelk Server refuses any other host.")
        );
        connector.egress = whelk_core::connector_egress::ConnectorEgress::Unknown;
        assert_eq!(super::connector_reach(&connector), None);
    }

    #[test]
    fn a_direct_cloud_row_is_badged_before_any_answer() {
        let cloud = server_of_kind(crate::setup::KIND_ANTHROPIC);
        let sentence = super::cloud_badge_sentence(None, Some(&cloud));
        assert_eq!(
            sentence.as_deref(),
            Some("This chat leaves your network: Anthropic is a cloud provider.")
        );
    }

    #[test]
    fn a_local_row_with_no_answer_is_not_badged() {
        let mut local = server_of_kind(whelk_record::store::KIND_OPENAI_COMPAT);
        local.base_url = "http://localhost:1234".into();
        assert_eq!(super::cloud_badge_sentence(None, Some(&local)), None);
        assert_eq!(super::cloud_badge_sentence(None, None), None);
    }

    #[test]
    fn a_cloud_openai_compatible_row_is_badged_before_any_answer() {
        let mut cloud = server_of_kind(whelk_record::store::KIND_OPENAI_COMPAT);
        cloud.name = "OpenRouter (cloud)".into();
        cloud.base_url = "https://openrouter.ai/api/v1".into();
        assert_eq!(
            super::cloud_badge_sentence(None, Some(&cloud)).as_deref(),
            Some("This chat leaves your network: OpenRouter (cloud) is a cloud provider.")
        );
    }

    #[test]
    fn the_answer_the_server_gave_decides_over_the_row() {
        let local = server_of_kind(whelk_record::store::KIND_OPENAI_COMPAT);
        let cloud_answer = crate::chat::TurnAnswer {
            upstream: Some("anthropic".into()),
            cloud: true,
        };
        assert_eq!(
            super::cloud_badge_sentence(Some(&cloud_answer), Some(&local)).as_deref(),
            Some("This chat's last turn left your network: the server answered it with anthropic.")
        );
        let local_answer = crate::chat::TurnAnswer {
            upstream: Some("box".into()),
            cloud: false,
        };
        let cloud = server_of_kind(crate::setup::KIND_ANTHROPIC);
        assert_eq!(
            super::cloud_badge_sentence(Some(&local_answer), Some(&cloud)),
            None
        );
    }

    #[test]
    fn a_brain_answer_shows_its_badge_each_fact_and_each_source() {
        let fact = whelk_core::brain::BrainFact {
            id: "3f2a9c1d".into(),
            text: "The train cuts on the 1st.".into(),
            label: "open".into(),
            valid_at: None,
            invalid_at: None,
            confidence: None,
            sources: vec![whelk_core::brain::BrainSource {
                source: "session".into(),
                at: Some("2026-10-01T08:30:00Z".into()),
                seat: Some("alice".into()),
                ..Default::default()
            }],
        };
        let shown: Vec<String> =
            super::brain_view_lines(std::slice::from_ref(&fact), &[], false, false, None)
                .into_iter()
                .map(|(text, _)| text)
                .collect();
        assert_eq!(
            shown,
            [
                "Org brain, on your server",
                "The train cuts on the 1st.",
                "Current",
                "session · 2026-10-01 · alice"
            ]
        );
        let cited = super::brain_view_lines(&[fact], &[], true, false, None);
        assert_eq!(cited[0].0, "Cited from the org brain, on your server");
    }

    #[test]
    fn an_earlier_brain_fact_shows_its_day_range_and_abstain_shows_no_answer() {
        let fact = whelk_core::brain::BrainFact {
            id: "3f2a9c1d".into(),
            text: "The office was on Main Street.".into(),
            label: "address".into(),
            valid_at: Some("2024-01-05T09:00:00Z".into()),
            invalid_at: Some("2025-03-01T00:00:00Z".into()),
            confidence: None,
            sources: Vec::new(),
        };
        let shown: Vec<String> = super::brain_view_lines(&[fact], &[], false, false, None)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(
            shown,
            [
                "Org brain, on your server",
                "The office was on Main Street.",
                "2024-01-05 to 2025-03-01"
            ]
        );
        let abstained: Vec<String> =
            super::brain_view_lines(&[], &[], false, true, Some("No fact cleared the bar."))
                .into_iter()
                .map(|(text, _)| text)
                .collect();
        assert_eq!(
            abstained,
            ["Org brain, on your server", "No fact cleared the bar."]
        );
    }

    #[test]
    fn a_dsh_server_reads_as_the_deepseek_harness() {
        assert_eq!(
            super::kind_word(crate::setup::KIND_WHELK_HUB),
            "Whelk Server"
        );
        assert_eq!(
            super::kind_word(crate::setup::KIND_ACP_DSH),
            "DeepSeek Harness",
            "an acp_dsh server reads with the label Apple shows, not the generic Agent server"
        );
        assert_eq!(
            super::kind_word(crate::setup::KIND_ON_DEVICE),
            "Chat server"
        );
        assert_eq!(
            super::kind_word(crate::setup::KIND_OPENCODE),
            "Agent server"
        );
    }

    fn attach_store(name: &str) -> crate::store::Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("whelk-linux-attach-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        crate::store::Store::open(&path, "test-key").expect("opens")
    }

    fn hub_server_row() -> crate::store::Server {
        crate::store::Server {
            id: "hub1".to_string(),
            name: "Your server".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            kind: crate::setup::KIND_WHELK_HUB.to_string(),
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
    fn a_hub_with_a_workspace_and_a_default_model_offers_both() {
        let server = hub_server_row();
        assert_eq!(
            super::default_arm_workspace_and_model(&server),
            Some(("/src/whelk".to_string(), "qwen3".to_string()))
        );
    }

    #[test]
    fn a_hub_with_no_default_model_falls_back_to_the_cached_list() {
        let mut server = hub_server_row();
        server.default_model = None;
        server.set_cached_models(&["cached-model".to_string()]);
        assert_eq!(
            super::default_arm_workspace_and_model(&server),
            Some(("/src/whelk".to_string(), "cached-model".to_string()))
        );
    }

    #[test]
    fn a_hub_with_no_model_at_all_offers_nothing() {
        let mut server = hub_server_row();
        server.default_model = None;
        assert_eq!(super::default_arm_workspace_and_model(&server), None);
    }

    #[test]
    fn a_hub_with_no_workspace_offers_nothing() {
        let mut server = hub_server_row();
        server.workspace = None;
        assert_eq!(super::default_arm_workspace_and_model(&server), None);
    }

    #[test]
    fn a_hub_with_a_blank_workspace_offers_nothing() {
        let mut server = hub_server_row();
        server.workspace = Some("   ".to_string());
        assert_eq!(
            super::default_arm_workspace_and_model(&server),
            None,
            "a blank workspace is no workspace, so auto-arm never invents one"
        );
    }

    fn session_row(session_id: &str) -> whelk_server_client::HubSessionSummary {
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
    fn attach_conversation_arms_a_fresh_deduped_conversation() {
        let mut store = attach_store("dedupe");
        let server = hub_server_row();

        let (first, first_cursor) =
            super::attach_conversation(&mut store, &server, &session_row("ses_3"))
                .expect("attaches");
        assert_eq!(first_cursor, None, "a fresh attach replays from the start");
        let armed = store.armed_conversations().expect("reads");
        assert_eq!(armed.len(), 1);
        assert_eq!(armed[0].session_id, "ses_3");
        assert_eq!(armed[0].conversation_id, first);

        store.set_agent_cursor(&first, 42).expect("cursor advances");
        let (second, second_cursor) =
            super::attach_conversation(&mut store, &server, &session_row("ses_3")).expect("again");
        assert_eq!(first, second, "a second attach reuses the conversation");
        assert_eq!(
            second_cursor,
            Some(42),
            "a second attach resumes from the cursor rather than replaying and doubling the log"
        );
        assert_eq!(store.armed_conversations().expect("reads").len(), 1);
    }

    #[test]
    fn every_syntax_color_is_a_ledger_token() {
        use whelk_core::highlight::TokenKind;
        let stylesheet = format!(
            "{}{}",
            crate::theme::LEDGER_LIGHT_CSS,
            crate::theme::LEDGER_DARK_CSS
        );
        for kind in [
            TokenKind::Comment,
            TokenKind::Str,
            TokenKind::Number,
            TokenKind::Keyword,
            TokenKind::Type,
        ] {
            for dark in [false, true] {
                let (color, _) = super::syntax_color(kind, dark)
                    .unwrap_or_else(|| panic!("{kind:?} in {} has no color", appearance(dark)));
                assert!(
                    stylesheet.to_lowercase().contains(&color.to_lowercase()),
                    "{color} is not a color theme.rs names, so it is outside the identity"
                );
            }
        }
        assert_eq!(super::syntax_color(TokenKind::Plain, false), None);
        assert_eq!(super::syntax_color(TokenKind::Plain, true), None);
    }

    #[test]
    fn a_comment_is_full_secondary_and_set_apart_by_italic() {
        use whelk_core::highlight::TokenKind;
        for dark in [false, true] {
            let comment = super::syntax_color(TokenKind::Comment, dark).expect("comment");
            let type_name = super::syntax_color(TokenKind::Type, dark).expect("type");
            assert_eq!(comment.0, type_name.0, "both are secondary, as elsewhere");
            assert_eq!(
                comment.1,
                100,
                "a comment at less than full secondary falls under 4.5:1 on surface in {}",
                appearance(dark)
            );
            assert_eq!(type_name.1, 100);

            let keyword = super::syntax_color(TokenKind::Keyword, dark).expect("keyword");
            assert_eq!(keyword.1, 75, "Apple and Android draw a keyword at 0.75");
        }
    }

    fn appearance(dark: bool) -> &'static str {
        if dark {
            "dark"
        } else {
            "light"
        }
    }

    #[test]
    fn highlighted_markup_keeps_the_whole_block() {
        let code = "let a = 1 // note\nlet b = \"x & y\"\n";
        let markup = super::highlighted_markup("swift", code, false);
        assert!(markup.contains("note"));
        assert!(
            markup.contains("&amp;"),
            "an ampersand must be escaped: {markup}"
        );
        assert!(
            !markup.contains(" & "),
            "a raw ampersand breaks Pango: {markup}"
        );
        assert!(
            markup.contains("alpha=\"100%\" style=\"italic\">// note</span>"),
            "the comment is full strength and italic: {markup}"
        );
        assert_eq!(
            markup.matches("style=\"italic\"").count(),
            1,
            "only the comment is italic: {markup}"
        );
    }
    use super::*;

    fn grant_at(name: &str, root: &std::path::Path) -> whelk_record::store::MentionGrant {
        whelk_record::store::MentionGrant {
            id: format!("g-{name}"),
            name: name.to_string(),
            token: root.display().to_string(),
            granted_at: 1,
        }
    }

    #[test]
    fn a_mention_of_a_granted_folder_reads_it() {
        let root = std::env::temp_dir().join(format!("whelk-grant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).expect("temp folder");
        std::fs::write(root.join("plan.md"), "the plan").expect("a file");
        std::fs::write(root.join("sub/deep.txt"), "deeper").expect("another");

        let grants = vec![grant_at("notes", &root)];

        let one = resolve_against_grants(&grants, "notes", "notes/plan.md").expect("a snapshot");
        assert_eq!(one.mention, "notes/plan.md", "recorded as it was typed");
        assert_eq!(one.text, "the plan");
        assert_eq!(one.files.len(), 1);

        let whole = resolve_against_grants(&grants, "notes", "notes").expect("a snapshot");
        assert!(whole.text.contains("the plan"), "{}", whole.text);
        assert!(whole.text.contains("deeper"), "{}", whole.text);
        assert_eq!(whole.files.len(), 2, "both files, walked");

        let missing =
            resolve_against_grants(&grants, "notes", "notes/gone.md").expect("a snapshot");
        assert!(missing.text.is_empty());
        assert!(missing.files.is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mention_cannot_climb_out_of_its_grant() {
        let root = std::env::temp_dir().join(format!("whelk-jail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp folder");
        std::fs::write(root.join("inside.txt"), "in").expect("a file");
        let grants = vec![grant_at("notes", &root)];

        assert!(
            resolve_against_grants(&grants, "notes", "notes/../../etc/passwd").is_none(),
            "a climb out of the grant is refused"
        );
        assert_eq!(
            resolve_against_grants(&grants, "notes", "notes/inside.txt")
                .expect("a snapshot")
                .text,
            "in"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mention_naming_no_held_grant_resolves_to_nothing() {
        assert!(resolve_against_grants(&[], "notes", "notes/plan.md").is_none());
    }

    #[test]
    fn a_refused_command_says_what_and_how_to_fix_it() {
        use whelk_core::composer::CommandRefusal as Refusal;
        let say = |refusal, args: &[&str]| {
            command_refusal_sentence(
                refusal,
                &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            )
        };

        assert_eq!(
            say(Refusal::UnknownCommand, &["lop"]),
            "There is no /lop command. There are /loop, /stop, /model, /spend, /folder and /net."
        );
        assert_eq!(
            say(Refusal::UnknownNetAction, &["sideways"]),
            "/net has no sideways. It takes status, join, leave and open."
        );
        assert_eq!(
            say(Refusal::FolderNameRequired, &[]),
            "/folder forget needs the name of a folder, as /folder lists it."
        );
        assert_eq!(
            say(Refusal::UnknownFolderAction, &["frobnicate"]),
            "/folder has no frobnicate. It takes add, list and forget."
        );
        assert_eq!(
            say(Refusal::UnknownFlag, &["forever"]),
            "/loop has no --forever. It takes --iterations, --until and --spend."
        );
        assert_eq!(
            say(Refusal::IterationsOutOfRange, &["900", "50"]),
            "--iterations takes a whole number from 1 to 50."
        );
        assert_eq!(
            say(Refusal::SpendNotAnAmount, &["lots"]),
            "--spend takes an amount like 2.50, not \"lots\"."
        );
        assert_eq!(
            say(Refusal::TakesNoArguments, &["stop"]),
            "/stop takes nothing after it."
        );
    }

    fn shared(fingerprint: Option<&str>) -> whelk_core::preset::SharedPreset {
        whelk_core::preset::SharedPreset {
            version: 1,
            name: "Reviewer".to_string(),
            system_prompt: "Read the diff whole.".to_string(),
            model_id: Some("qwen3-30b".to_string()),
            connector_ids: vec!["repo".to_string()],
            author: Some("Somebody Else".to_string()),
            exported_at: 1_704_067_200,
            origin: Some("team".to_string()),
            fingerprint: fingerprint.map(str::to_string),
            signed_by: None,
            signature: None,
        }
    }

    #[test]
    fn an_imported_preset_keeps_its_provenance_and_drops_the_author_server() {
        let preset = imported_preset(
            shared(Some("abc123")),
            whelk_core::preset::PresetOrigin::Url,
            "preset-1",
            99,
        );

        assert_eq!(
            preset.origin.as_deref(),
            Some(
                whelk_core::preset::preset_origin_wire(whelk_core::preset::PresetOrigin::Url)
                    .as_str()
            ),
            "the file said `team` and it is not the file's to say"
        );

        assert_eq!(preset.fingerprint.as_deref(), Some("abc123"));
        assert_eq!(
            preset.exported_at,
            Some(1_704_067_200),
            "it is inside the fingerprint, so sharing this onward has to reproduce it"
        );

        assert_eq!(preset.server_id, None);
        assert_eq!(preset.model_id.as_deref(), Some("qwen3-30b"));
        assert_eq!(preset.author.as_deref(), Some("Somebody Else"));
        assert_eq!(preset.connector_ids, vec!["repo".to_string()]);
        assert_eq!(preset.created_at, 99, "when this device received it");
    }

    #[test]
    fn an_unknown_connector_state_is_said_rather_than_guessed() {
        assert_eq!(
            whelk_server_client::auth_sentence("connected"),
            "Connected."
        );
        assert!(whelk_server_client::auth_sentence("needs_auth").contains("Sign in"));
        assert!(whelk_server_client::auth_sentence("needs_setup").contains("client id"));

        let unknown = whelk_server_client::auth_sentence("awaiting_consent");
        assert!(
            unknown.contains("awaiting_consent"),
            "a state this build does not know is quoted, not translated: {unknown}"
        );
        assert!(
            !unknown.contains("client id"),
            "and it must not be mistaken for one that needs setting up: {unknown}"
        );
    }

    #[test]
    fn a_preset_that_travels_keeps_the_stamp_it_was_sent_with() {
        let sent = whelk_core::preset::stamp_preset(
            shared(None),
            whelk_core::preset::PresetOrigin::HandMade,
        );
        let fingerprint = sent
            .fingerprint
            .clone()
            .expect("stamping computes one over the body");

        let file = whelk_core::preset::encode_preset(sent);
        let decoded = whelk_core::preset::decode_preset(file)
            .preset
            .expect("what this build wrote, this build reads");
        let received = imported_preset(
            decoded,
            whelk_core::preset::PresetOrigin::Url,
            "preset-received",
            123,
        );

        assert_eq!(
            received.fingerprint.as_deref(),
            Some(fingerprint.as_str()),
            "the recipient keeps the author's fingerprint, never one of its own"
        );
        assert_eq!(
            received.origin.as_deref(),
            Some(
                whelk_core::preset::preset_origin_wire(whelk_core::preset::PresetOrigin::Url)
                    .as_str()
            )
        );
    }

    #[test]
    fn a_preset_with_no_fingerprint_records_no_export_time() {
        let preset = imported_preset(
            shared(None),
            whelk_core::preset::PresetOrigin::HandMade,
            "preset-2",
            7,
        );
        assert_eq!(preset.fingerprint, None);
        assert_eq!(preset.exported_at, None);
    }

    #[test]
    fn spend_reports_the_session_and_only_a_running_loop() {
        let session_only = whelk_server_client::LoopStatus {
            active: false,
            spent_micros: Some(2_500_000),
            loop_spent_micros: None,
            spend_cap_micros: None,
            rule_flags: Vec::new(),
            hooks_run: Vec::new(),
        };
        assert_eq!(spend_sentence(&session_only), "2.50 spent this session.");

        let running = whelk_server_client::LoopStatus {
            active: true,
            spent_micros: Some(2_500_000),
            loop_spent_micros: Some(400_000),
            spend_cap_micros: Some(1_000_000),
            rule_flags: Vec::new(),
            hooks_run: Vec::new(),
        };
        assert_eq!(
            spend_sentence(&running),
            "2.50 spent this session. Loop cap 1.00, 0.40 used."
        );
    }

    #[test]
    fn a_zero_cap_is_reported_rather_than_hidden() {
        let capped = whelk_server_client::LoopStatus {
            active: true,
            spent_micros: Some(0),
            loop_spent_micros: Some(0),
            spend_cap_micros: Some(0),
            rule_flags: Vec::new(),
            hooks_run: Vec::new(),
        };
        assert_eq!(
            spend_sentence(&capped),
            "0.00 spent this session. Loop cap 0.00, 0.00 used."
        );
    }

    #[test]
    fn a_hub_that_reports_no_spend_says_so_rather_than_reporting_zero() {
        let silent = whelk_server_client::LoopStatus {
            active: false,
            spent_micros: None,
            loop_spent_micros: None,
            spend_cap_micros: None,
            rule_flags: Vec::new(),
            hooks_run: Vec::new(),
        };
        assert_eq!(
            spend_sentence(&silent),
            "This server does not report what a session has spent."
        );
    }

    #[test]
    fn an_armed_loop_says_what_bounds_it() {
        let free = whelk_core::composer::LoopCommand {
            prompt: "fix the tests".to_string(),
            max_iterations: 20,
            done_marker: None,
            max_spend_micros: 0,
        };
        assert_eq!(
            loop_armed_sentence(&free),
            "Loop set for 20 turns. No paid calls."
        );

        let capped = whelk_core::composer::LoopCommand {
            max_spend_micros: 2_500_000,
            ..free
        };
        assert_eq!(
            loop_armed_sentence(&capped),
            "Loop set for 20 turns, up to 2.50 in paid calls."
        );
    }

    fn conversation_at(id: &str, pinned: bool, updated_at: i64) -> crate::store::Conversation {
        crate::store::Conversation {
            id: id.to_string(),
            title: id.to_string(),
            created_at: 1,
            updated_at,
            pinned,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        }
    }

    const NOW: i64 = 1_786_968_000_000;
    const DAY: i64 = 86_400_000;

    #[test]
    fn pinned_leads_and_the_rest_are_dated() {
        let rows = vec![
            conversation_at("pinned", true, NOW),
            conversation_at("today", false, NOW),
            conversation_at("yesterday", false, NOW - DAY),
        ];
        let groups = grouped_rows(rows, NOW, 0);
        let headings: Vec<Option<String>> = groups.iter().map(|(h, _)| h.clone()).collect();
        assert_eq!(
            headings,
            vec![
                Some("Pinned".to_string()),
                Some("Today".to_string()),
                Some("Yesterday".to_string()),
            ]
        );
        assert_eq!(groups[0].1.len(), 1);
        assert_eq!(groups[0].1[0].id, "pinned");
    }

    #[test]
    fn everything_pinned_still_gets_the_heading() {
        let rows = vec![
            conversation_at("a", true, NOW),
            conversation_at("b", true, NOW),
        ];
        let groups = grouped_rows(rows, NOW, 0);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0.as_deref(), Some("Pinned"));
    }

    #[test]
    fn nothing_pinned_draws_no_pinned_heading() {
        let groups = grouped_rows(vec![conversation_at("a", false, NOW)], NOW, 0);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0.as_deref(), Some("Today"));
    }

    #[test]
    fn an_empty_list_has_no_groups() {
        assert!(grouped_rows(Vec::new(), NOW, 0).is_empty());
    }

    #[test]
    fn the_groups_are_in_the_cores_order() {
        let rows = vec![
            conversation_at("old", false, NOW - 200 * DAY),
            conversation_at("today", false, NOW),
            conversation_at("week", false, NOW - 3 * DAY),
        ];
        let groups = grouped_rows(rows, NOW, 0);
        let ids: Vec<&str> = groups.iter().map(|(_, rows)| rows[0].id.as_str()).collect();
        assert_eq!(ids, vec!["today", "week", "old"]);
    }

    #[test]
    fn one_bucket_is_one_group() {
        let rows = vec![
            conversation_at("a", false, NOW),
            conversation_at("b", false, NOW - 3_600_000),
        ];
        let groups = grouped_rows(rows, NOW, 0);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].1.len(), 2);
    }

    #[test]
    fn a_recent_message_reads_as_a_short_span() {
        let now = 1_786_968_000_000;
        assert_eq!(relative_time(now, now), "just now");
        assert_eq!(relative_time(now - 30_000, now), "just now");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5m");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3h");
        assert_eq!(relative_time(now - 2 * 86_400_000, now), "2d");
    }

    #[test]
    fn an_old_message_reads_as_a_date() {
        let now = 1_786_968_000_000;
        let old = relative_time(now - 30 * 86_400_000, now);
        assert!(!old.ends_with('d'), "still a day count: {old}");
        assert!(!old.is_empty());
    }

    #[test]
    fn a_message_from_the_future_reads_as_now() {
        let now = 1_786_968_000_000;
        assert_eq!(relative_time(now + 60_000, now), "just now");
    }

    #[test]
    fn markup_escaping_is_ordered_correctly() {
        assert_eq!(escape_markup("<div>"), "&lt;div&gt;");
        assert_eq!(escape_markup("a & b"), "a &amp; b");
        assert_eq!(escape_markup("&<"), "&amp;&lt;");
        assert_eq!(escape_markup("\"quoted\""), "&quot;quoted&quot;");
    }

    #[test]
    fn escaped_text_is_parseable_markup() {
        for raw in [
            "<div class=\"x\">",
            "a & b < c > d",
            "it's",
            "<script>alert(1)</script>",
        ] {
            let escaped = escape_markup(raw);
            assert!(!escaped.contains('<'), "a bracket survived: {escaped}");
            assert!(
                !escaped.contains("&amp;lt;"),
                "the ampersand was escaped after the bracket: {escaped}"
            );
        }
    }

    #[test]
    fn the_auth_sentences_match_the_apple_client() {
        let swift = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate sits inside the repository")
            .join("Whelk/Views/ConnectorsView.swift");
        let text = std::fs::read_to_string(swift)
            .expect("Apple's connectors view")
            .replace("\\\"", "\"");

        for state in [
            "not_required",
            "connected",
            "needs_auth",
            "needs_setup",
            "error",
        ] {
            let sentence = whelk_server_client::auth_sentence(state);
            assert!(
                text.contains(&sentence),
                "Apple does not carry this client's {state} sentence: {sentence:?}"
            );
        }

        let unknown = whelk_server_client::auth_sentence("something-new");
        let (before, after) = unknown
            .split_once("something-new")
            .expect("the state is interpolated into the sentence");
        assert!(
            text.contains(before),
            "Apple's unknown-state sentence drifted: {before:?}"
        );
        assert!(
            text.contains(after),
            "Apple's unknown-state sentence drifted: {after:?}"
        );
    }
}

#[cfg(test)]
mod managed_policy_tests {
    use super::*;
    use whelk_core::managed_policy::{
        managed_policy_after, verify_managed_policy, ManagedPolicyStatus, TrustedRoot,
    };
    use whelk_core::policy::TeamPolicy;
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

    fn app() -> Rc<App> {
        let path = std::env::temp_dir().join(format!("whelk-policy-{}.db", mint_id("t")));
        let store = crate::store::Store::open(&path, "test-key").expect("a store");
        let app = App::new(store, path, "test-key".to_string());
        *app.policy_roots.borrow_mut() = roots(&fixture());
        app
    }

    fn managed_app() -> Rc<App> {
        let app = app();
        app.adopt_managed_answers(vec![Some(text(&fixture(), "signed"))], now_ms() / 1000)
            .expect("adopts");
        app
    }

    fn server(kind: &str, name: &str) -> crate::store::Server {
        crate::store::Server {
            id: mint_id("srv"),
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

    fn conversation(app: &App, id: &str, updated_at: i64) {
        app.store
            .borrow()
            .create_conversation(&crate::store::Conversation {
                id: id.to_string(),
                title: id.to_string(),
                created_at: updated_at,
                updated_at,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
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
        let app = app();
        app.save_team_policy(&TeamPolicy {
            set_by: Some("Team".to_string()),
            connector_allowlist: Some(vec!["github".to_string()]),
            ..TeamPolicy::default()
        })
        .expect("roster policy");
        let none = FakeHub::start(|_| Answer::Json(404, serde_json::json!({})));
        let answer = whelk_server_client::managed_policy::answer(none.base_url(), None, None);
        app.adopt_managed_answers(vec![answer], now_ms() / 1000)
            .expect("adopts");
        assert_eq!(app.managed_policy(), None);
        assert_eq!(
            app.team_policy(),
            TeamPolicy {
                set_by: Some("Team".to_string()),
                connector_allowlist: Some(vec!["github".to_string()]),
                ..TeamPolicy::default()
            },
            "with no Enterprise module the roster policy is the whole policy, as before"
        );

        let signed: serde_json::Value = serde_json::from_str(&text(&fixture, "signed")).unwrap();
        let managing = FakeHub::start(move |_| Answer::ok(signed.clone()));
        let answer = whelk_server_client::managed_policy::answer(managing.base_url(), None, None);
        app.adopt_managed_answers(vec![answer], now_ms() / 1000)
            .expect("adopts");
        assert_eq!(app.team_policy().set_by.as_deref(), Some("acme"));

        app.adopt_managed_answers(vec![Some(text(&fixture, "tampered"))], now_ms() / 1000)
            .expect("adopts");
        assert_eq!(
            app.store
                .borrow()
                .setting(whelk_record::store::MANAGED_POLICY_KEY)
                .unwrap(),
            Some(text(&fixture, "signed"))
        );
        assert!(app.team_policy().lock_servers);
    }

    #[test]
    fn the_managed_lock_names_the_org() {
        let app = managed_app();
        assert!(app.team_policy().lock_servers);
        assert_eq!(
            app.servers_locked_note(),
            "acme manages the server list, so it can't be changed here."
        );
    }

    #[test]
    fn the_cloud_switch_refuses_a_send_and_an_add_and_allows_a_local_server() {
        let app = managed_app();
        assert_eq!(
            app.send_refusal(&server("anthropic", "Claude")).as_deref(),
            Some(
                "acme turned off cloud models, so this chat can't be sent to Claude. Pick a \
                 server on your own network."
            )
        );
        assert_eq!(app.send_refusal(&server("openai_compat", "Studio")), None);
        let cloud_host = crate::store::Server {
            base_url: "https://api.openai.com/v1".to_string(),
            ..server("openai_compat", "OpenAI")
        };
        assert!(app.send_refusal(&cloud_host).is_some());
        assert_eq!(
            app.kind_refusal(crate::setup::KIND_ANTHROPIC).as_deref(),
            Some("acme turned off cloud models, so cloud servers can't be used here.")
        );
        assert_eq!(app.kind_refusal(crate::setup::KIND_WHELK_HUB), None);
        assert!(app
            .add_refusal("openai_compat", "https://api.openai.com/v1")
            .is_some());
        assert_eq!(
            app.add_refusal("openai_compat", "http://192.168.1.50:1234/v1"),
            None
        );
        assert_eq!(
            self::app().send_refusal(&server("anthropic", "Claude")),
            None
        );
    }

    #[test]
    fn the_allowlist_and_the_ceiling_bind_what_an_arm_sends() {
        let policy = managed_app().team_policy();
        let grants = arm_grants(
            &policy,
            crate::setup::KIND_WHELK_HUB,
            Some("network_only"),
            vec!["github".to_string(), "slack".to_string()],
            true,
        );
        assert_eq!(grants.policy, Some("writes"));
        assert_eq!(grants.connectors, vec!["github".to_string()]);
        assert!(!grants.memory);
        let catalog = whelk_server_client::ConnectorCatalog {
            connectors: ["github", "slack"]
                .into_iter()
                .map(|id| whelk_server_client::Connector {
                    id: id.to_string(),
                    display_name: id.to_string(),
                    badged: false,
                    enabled: false,
                    auth: "none".to_string(),
                    cost_micros: None,
                    access: None,
                    egress: whelk_core::connector_egress::ConnectorEgress::Unknown,
                })
                .collect(),
            unreadable: 0,
        };
        let shown: Vec<String> = whelk_server_client::allowed_by(catalog, &policy)
            .connectors
            .into_iter()
            .map(|connector| connector.id)
            .collect();
        assert_eq!(shown, vec!["github".to_string()]);
    }

    #[test]
    fn retention_prunes_an_old_conversation_and_keeps_a_new_one() {
        let app = managed_app();
        let now = now_ms();
        conversation(&app, "old", now - 31 * 86_400_000);
        conversation(&app, "new", now - 86_400_000);
        assert_eq!(app.apply_retention(now).unwrap(), vec!["old".to_string()]);
        let left: Vec<String> = app
            .store
            .borrow()
            .conversations()
            .unwrap()
            .into_iter()
            .map(|it| it.id)
            .collect();
        assert_eq!(left, vec!["new".to_string()]);
    }
}
