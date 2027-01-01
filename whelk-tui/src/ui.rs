use std::io::stdout;
use std::time::Duration;

use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::ExecutableCommand;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::{Frame, Terminal};

use whelk_core::diff_palette::DIFF_PALETTE_KEY;
use whelk_core::event::{Role, ToolCallStatus};
use whelk_core::projection::{Segment, ToolCallView};
use whelk_core::work_turn::{MessageFold, TurnPhase, WorkTurn};

use crate::chat::{self, Problem, Record, Update};
use crate::theme::{self, Ledger};

mod agents;
mod board;
pub(crate) mod composer;
mod documents;
mod follow_ups;
pub(crate) mod overlays;
mod policy;
mod route_offer;
pub(crate) mod servers;
pub(crate) mod status;
mod trace;
pub(crate) mod transcript;
mod update;
mod watch;

use composer::*;
use overlays::*;
use servers::*;
use status::*;
use transcript::*;

const TICK: Duration = Duration::from_millis(50);
const IMAGES_WITHHELD: &str = "the model of this session takes text only, so the images were not sent. Pick a model that takes images with /model, or describe the picture.";

pub(crate) enum ChatRoute {
    Ready(Box<whelk_record::store::Server>, String),
    NoModel(String),
    Unavailable,
}

pub(crate) struct App {
    record: Record,
    ledger: Ledger,
    conversations: Vec<whelk_record::store::Conversation>,
    selected: usize,
    transcript: whelk_core::projection::TranscriptState,
    typed: String,
    caret: Option<usize>,
    approval_focus: bool,
    aborting: Option<std::sync::mpsc::Receiver<Result<(), whelk_server_client::HubStreamEnd>>>,
    notice: Option<(String, bool)>,
    model_gap: Option<String>,
    backfilling: Vec<(String, std::sync::mpsc::Receiver<Result<Probed, String>>)>,
    netting: Option<std::sync::mpsc::Receiver<whelk_server_client::overlay::OverlayState>>,
    streaming: Option<Turn>,
    arriving: Vec<whelk_record::store::StoredEvent>,
    overlay: Option<Overlay>,
    picker: Option<Mentions>,
    pending: Vec<whelk_record::attachment::Attachment>,
    sending: Option<
        std::sync::mpsc::Receiver<
            Result<whelk_server_client::TurnSent, whelk_server_client::HubStreamEnd>,
        >,
    >,
    follow_up_send: Option<follow_ups::FollowUpSend>,
    commanding: Option<
        std::sync::mpsc::Receiver<Result<(String, bool), whelk_server_client::HubStreamEnd>>,
    >,
    /// A permission answer on its way to the server. The call used to run on
    /// the draw thread, so a slow server froze the screen on allow or deny.
    answering: Option<std::sync::mpsc::Receiver<Result<(), whelk_server_client::HubStreamEnd>>>,
    responding_option: Option<usize>,
    rewinding: Option<std::sync::mpsc::Receiver<Result<bool, whelk_server_client::HubStreamEnd>>>,
    transcript_rows: std::cell::RefCell<Vec<MessageRows>>,
    brain_seen: std::cell::RefCell<Vec<whelk_core::brain::BrainCall>>,
    live: Option<LiveFold>,
    armed: std::collections::HashMap<String, ArmedSession>,
    watching: Option<watch::Watching>,
    arming: std::collections::HashMap<String, ArmingInFlight>,
    /// Conversations other than the selected one holding a permission request
    /// nobody has answered: the status bar counts them, and the terminal rang
    /// when each arrived.
    needs_you: std::collections::HashSet<String>,
    transcript_scroll: Option<usize>,
    transcript_bottom: usize,
    transcript_page: usize,
    tool_focus: Option<whelk_core::event::ToolCallId>,
    seat_renew: Option<std::sync::mpsc::Receiver<Option<String>>>,
    tool_cards: std::cell::RefCell<std::collections::HashMap<ToolCardKey, ToolCard>>,
    prose_streams: std::cell::RefCell<std::collections::HashMap<ProseKey, ProseStream>>,
    /// What the server said beside each conversation's last answer: the
    /// upstream that took the turn and whether it left the network. The
    /// status line's CLOUD badge is drawn from this, per turn (RD-912).
    answered: std::collections::HashMap<String, chat::TurnAnswer>,
    recording: Option<whelk_speech::Recording>,
    transcribing: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    meeting: Option<(whelk_speech::Recording, Option<whelk_speech::Recording>)>,
    meeting_transcribing: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    first_answer: Option<String>,
    retry_at: Option<(String, i64)>,
    cloud_answered: std::collections::HashSet<String>,
    move_offer: whelk_server_client::move_offer::MoveOffer,
    footer_detail: bool,
    sync: Option<crate::sync_worker::SyncWorker>,
    sync_invite: Option<bool>,
    sync_invite_probe: Option<std::sync::mpsc::Receiver<Option<bool>>>,
    away: Option<whelk_server_client::HubAway>,
    away_probe: Option<std::sync::mpsc::Receiver<Option<whelk_server_client::HubAway>>>,
    policy_fetch: Option<policy::PolicyAnswers>,
    policy_roots: Vec<whelk_core::managed_policy::TrustedRoot>,
}

type ToolCardKey = (whelk_core::event::MessageId, whelk_core::event::ToolCallId);

type ProseKey = (whelk_core::event::MessageId, usize);

struct ProseStream {
    stream: whelk_core::markdown::MarkdownStream,
    blocks: Vec<whelk_core::markdown::MarkdownBlock>,
    ledger: Ledger,
}

impl ProseStream {
    fn new(ledger: Ledger) -> Self {
        Self {
            stream: whelk_core::markdown::MarkdownStream::new(),
            blocks: Vec::new(),
            ledger,
        }
    }
}

#[derive(PartialEq)]
struct MessageKey {
    message: whelk_core::projection::TranscriptMessage,
    fold: MessageFold,
    focus: Option<whelk_core::event::ToolCallId>,
    ledger: Ledger,
    width: u16,
    first_answer: bool,
    tuck: bool,
}

struct MessageRows {
    key: MessageKey,
    lines: Vec<Line<'static>>,
    rows: Vec<usize>,
    total: usize,
    focus_line: Option<usize>,
}

struct LiveFold {
    conversation: String,
    folder: whelk_core::projection::Folder,
    last_seq: i64,
    stored: usize,
    arrived: usize,
}

struct ToolCard {
    revision: u64,
    focused: bool,
    ledger: Ledger,
    lines: Vec<Line<'static>>,
}

struct ArmingInFlight {
    plan: crate::arm::ArmPlan,
    since: i64,
    receiver: std::sync::mpsc::Receiver<Result<String, String>>,
}

struct ArmedSession {
    session_id: String,
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    workspace: String,
    updates: std::sync::mpsc::Receiver<whelk_server_client::session::AgentUpdate>,
    written: std::sync::mpsc::Sender<bool>,
    reconnecting: Option<(u32, u64)>,
}

pub(crate) struct Search {
    query: String,
    results: whelk_record::search::Results,
    selected: usize,
    failed: bool,
}

pub(crate) struct Palette {
    query: String,
    selected: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PaletteAction {
    Diff,
    DiffColors,
    Units,
    Switch(usize),
    NewConversation,
    Arm,
    Rewind,
    Accept,
    Reject,
    Correct,
    Search,
    Connectors,
    Presets,
    Projects,
    Sessions,
    Waiting,
    Servers,
    Seat,
    Sync,
    Partner,
    Tools,
    ConnectorSetup,
    McpServers,
    Health,
    Archive,
    Artifacts,
    Documents,
    Agents,
    Board,
    About,
    Stop,
    Export,
    ExportJson,
    Help,
    Rename,
    Retry,
    RetryLater,
    EnableConnector,
    ContinueOnRoute,
    DropFollowUp,
    SealedCopy,
    CopyAnswer,
}

enum Overlay {
    Palette(Palette),
    Search(Search),
    Connectors(Connectors),
    Partner(Box<PartnerForm>),
    Presets(Picker<whelk_record::store::Preset>),
    Projects(Picker<whelk_record::store::Project>),
    AddServer(Box<AddServer>),
    Servers(ServersPanel),
    Arm(ArmForm),
    Correct(CorrectForm),
    Seat(SeatPanel),
    Sync(SyncPanel),
    Devices(DevicesPanel),
    Skills(SkillsPanel),
    LinkDevice(Box<LinkForm>),
    Archive(ArchivePanel),
    Artifacts(ArtifactsPanel),
    Documents(documents::DocumentsPanel),
    Agents(agents::AgentsPanel),
    Board(board::BoardPanel),
    Sessions(SessionsPanel),
    Trace(trace::TracePanel),
    Waiting(WaitingPanel),
    About { scroll: u16 },
    Confirm(Destructive, String),
    Rename(RenameForm),
    Changes(Box<crate::changes::ChangesPanel>),
    Tools(Box<crate::tools::ToolsPanel>),
    ConnectorSetup(Box<crate::setup::ConnectorSetupPanel>),
    McpServers(Box<crate::setup::McpPanel>),
    Health(Box<crate::health::HealthPanel>),
    Council(Box<CouncilPanel>),
}

/// The start-a-council picker (WHK-608): the seats loaded from the armed
/// session, which the person picks before the council fans the prompt.
pub(crate) struct CouncilPanel {
    pub(crate) session: ArmedTarget,
    pub(crate) prompt: String,
    pub(crate) rows: Vec<whelk_server_client::CouncilSeatOption>,
    pub(crate) cursor: usize,
    pub(crate) picked: Vec<bool>,
    pub(crate) review: bool,
    pub(crate) chairman: Option<usize>,
}

pub(crate) struct WaitingPanel {
    fold: whelk_core::waiting::WaitingFold,
    selected: usize,
}

pub(crate) struct RenameForm {
    conversation: String,
    title: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Destructive {
    Rewind,
    Export,
    ExportJson,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExportFormat {
    Markdown,
    Json,
}

impl ExportFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            ExportFormat::Markdown => "md",
            ExportFormat::Json => "json",
        }
    }
}

pub(crate) struct ArmForm {
    conversation: String,
    servers: Vec<whelk_record::store::Server>,
    server: usize,
    workspace: String,
    model: String,
    field: ArmField,
    problem: Option<String>,
    known_workspaces: Vec<whelk_server_client::KnownWorkspace>,
    workspace_loading: Option<std::sync::mpsc::Receiver<WorkspaceListing>>,
    mcp: McpPick,
    rung: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ArmField {
    Server,
    Workspace,
    Model,
    Approval,
    Mcp,
}

impl ArmForm {
    fn chosen(&self) -> &whelk_record::store::Server {
        &self.servers[self.server]
    }

    fn fields(&self) -> Vec<ArmField> {
        let mut fields = vec![ArmField::Server, ArmField::Workspace, ArmField::Model];
        if self.rung.is_some() {
            fields.push(ArmField::Approval);
        }
        if !self.mcp.servers.is_empty() {
            fields.push(ArmField::Mcp);
        }
        fields
    }

    fn step_field(&mut self, forward: bool) {
        let fields = self.fields();
        let at = fields.iter().position(|it| *it == self.field).unwrap_or(0);
        let next = if forward {
            (at + 1) % fields.len()
        } else {
            (at + fields.len() - 1) % fields.len()
        };
        self.field = fields[next];
    }

    fn offered_models(&self) -> Vec<String> {
        let server = self.chosen();
        let mut models = server.cached_models();
        if let Some(default) = &server.default_model {
            if !models.contains(default) {
                models.insert(0, default.clone());
            }
        }
        models
    }

    fn step_model(&mut self, forward: bool) {
        let models = self.offered_models();
        if models.is_empty() {
            return;
        }
        let next = match models.iter().position(|it| *it == self.model) {
            Some(at) if forward => (at + 1) % models.len(),
            Some(at) => (at + models.len() - 1) % models.len(),
            None => 0,
        };
        self.model = models[next].clone();
    }

    fn step_workspace(&mut self, forward: bool) {
        if self.known_workspaces.is_empty() {
            return;
        }
        let paths: Vec<&str> = self
            .known_workspaces
            .iter()
            .map(|it| it.path.as_str())
            .collect();
        let next = match paths.iter().position(|it| *it == self.workspace) {
            Some(at) if forward => (at + 1) % paths.len(),
            Some(at) => (at + paths.len() - 1) % paths.len(),
            None => 0,
        };
        self.workspace = paths[next].to_string();
    }

    fn workspace_source(&self) -> Option<&str> {
        self.known_workspaces
            .iter()
            .find(|it| it.path == self.workspace)
            .map(|it| it.source.as_str())
    }
}

fn workspace_source_word(source: &str) -> &'static str {
    match source {
        "configured" => "the server's workspace",
        _ => "a recent session",
    }
}

fn mcp_listing(
    store: &whelk_record::store::Store,
    server: &whelk_record::store::Server,
) -> Option<std::sync::mpsc::Receiver<McpListing>> {
    if server.kind != whelk_record::store::KIND_WHELK_HUB {
        return None;
    }
    let (token, member) = crate::arm::credentials(store, server);
    let base_url = server.base_url.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let listed =
            whelk_server_client::mcp_servers(&base_url, token.as_deref(), member.as_deref())
                .map_err(|end| {
                    end.said()
                        .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
                });
        let _ = sender.send(listed);
    });
    Some(receiver)
}

type McpListing = Result<Vec<whelk_server_client::NamedMcpServer>, String>;

fn workspace_listing(
    store: &whelk_record::store::Store,
    server: &whelk_record::store::Server,
) -> Option<std::sync::mpsc::Receiver<WorkspaceListing>> {
    if server.kind != whelk_record::store::KIND_WHELK_HUB {
        return None;
    }
    let (token, member) = crate::arm::credentials(store, server);
    let base_url = server.base_url.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let listed =
            whelk_server_client::workspaces(&base_url, token.as_deref(), member.as_deref())
                .unwrap_or_default();
        let _ = sender.send(listed);
    });
    Some(receiver)
}

type WorkspaceListing = Vec<whelk_server_client::KnownWorkspace>;

#[derive(Default)]
pub(crate) struct McpPick {
    servers: Vec<whelk_server_client::NamedMcpServer>,
    picked: Vec<String>,
    cursor: usize,
    loading: Option<std::sync::mpsc::Receiver<McpListing>>,
    problem: Option<String>,
}

impl McpPick {
    fn toggle(&mut self) {
        let Some(server) = self.servers.get(self.cursor) else {
            return;
        };
        if !server.healthy {
            return;
        }
        if let Some(index) = self.picked.iter().position(|name| name == &server.name) {
            self.picked.remove(index);
        } else {
            self.picked.push(server.name.clone());
        }
    }

    fn chosen(&self) -> Vec<String> {
        whelk_server_client::picked_mcp_servers(&self.servers, &self.picked)
    }
}

pub(crate) struct CorrectForm {
    conversation: String,
    message_id: whelk_core::event::MessageId,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ArchiveMode {
    Menu,
    Export,
    Import,
}

pub(crate) struct ArchivePanel {
    mode: ArchiveMode,
    menu: usize,
    path: String,
    passphrase: String,
    again: String,
    field: usize,
    notice: Option<(String, bool)>,
    working: Option<std::sync::mpsc::Receiver<ArchiveJob>>,
}

impl ArchivePanel {
    fn new() -> Self {
        Self {
            mode: ArchiveMode::Menu,
            menu: 0,
            path: String::new(),
            passphrase: String::new(),
            again: String::new(),
            field: 0,
            notice: None,
            working: None,
        }
    }

    fn fields(&self) -> usize {
        match self.mode {
            ArchiveMode::Export => 3,
            ArchiveMode::Import => 2,
            ArchiveMode::Menu => 0,
        }
    }

    fn current(&mut self) -> Option<&mut String> {
        match (self.mode, self.field) {
            (ArchiveMode::Menu, _) => None,
            (_, 0) => Some(&mut self.path),
            (_, 1) => Some(&mut self.passphrase),
            (ArchiveMode::Export, 2) => Some(&mut self.again),
            _ => None,
        }
    }
}

enum ArchiveJob {
    Exported(Result<(), String>),
    Opened(Result<Vec<u8>, String>),
}

pub(crate) struct ArtifactsPanel {
    rows: Vec<whelk_core::artifact::ArtifactEntry>,
    selected: usize,
    exporting: bool,
    path: String,
    notice: Option<(String, bool)>,
}

pub(crate) struct SessionsPanel {
    rows: Vec<whelk_server_client::HubSessionSummary>,
    selected: usize,
    loading: Option<std::sync::mpsc::Receiver<SessionsLoad>>,
    notice: Option<(String, bool)>,
    sharing: Option<std::sync::mpsc::Receiver<watch::ShareResult>>,
    link: Option<String>,
}

/// The roster as a list: every server this device knows, to edit, remove
/// or test again. Before this, a row could be added and never seen, so a
/// mistyped address or a server that stopped existing was permanent.
pub(crate) struct ServersPanel {
    rows: Vec<whelk_record::store::Server>,
    selected: usize,
    notice: Option<(String, bool)>,
    /// The row `d` was pressed on once; a second `d` on the same row removes
    /// it. Any other key forgets the first press.
    confirming_remove: Option<String>,
    /// A re-probe in flight, with the id of the row it will update.
    probing: Option<(String, std::sync::mpsc::Receiver<Result<Probed, String>>)>,
    locked: bool,
    locked_by: Option<String>,
    managed_by: Option<String>,
}

impl ServersPanel {
    fn selected_row(&self) -> Option<&whelk_record::store::Server> {
        self.rows.get(self.selected)
    }
}

type SessionsLoad =
    Result<Vec<whelk_server_client::HubSessionSummary>, whelk_server_client::HubStreamEnd>;

pub(crate) struct SeatPanel {
    report: crate::seat::SeatReport,
    join: Option<JoinForm>,
    joining: Option<std::sync::mpsc::Receiver<JoinOutcome>>,
    inviting:
        Option<std::sync::mpsc::Receiver<Result<whelk_server_client::SeatInviteMade, String>>>,
    invite: Option<whelk_server_client::SeatInviteMade>,
    notice: Option<(String, bool)>,
}

struct JoinForm {
    invite: String,
    holder: String,
    servers: Vec<(String, String, String)>,
    server: usize,
    field: usize,
    problem: Option<String>,
}

impl JoinForm {
    const FIELDS: usize = 3;
    const SERVER_FIELD: usize = 2;

    fn text_field(&mut self) -> Option<&mut String> {
        match self.field {
            0 => Some(&mut self.invite),
            1 => Some(&mut self.holder),
            _ => None,
        }
    }
}

enum JoinOutcome {
    Joined {
        lease: String,
        device_key: Option<String>,
        server_id: String,
        holder: String,
    },
    Failed(String),
}

pub(crate) struct SyncPanel {
    enabled: bool,
    device: Option<String>,
    syncing: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    notice: Option<(String, bool)>,
}

pub(crate) struct DevicesPanel {
    pub(crate) result: Result<Vec<whelk_server_client::devices::DeviceSummary>, String>,
}

pub(crate) struct SkillsPanel {
    pub(crate) conversation_id: String,
    pub(crate) result: Result<Vec<whelk_server_client::skills::SkillSummary>, String>,
    pub(crate) chosen: Vec<String>,
    pub(crate) cursor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkRole {
    Choosing,
    Holder,
    Joiner,
}

enum LinkStage {
    Offered(String),
    Coded(String),
    Linked(Option<String>),
    Failed(String),
}

pub(crate) struct LinkForm {
    role: LinkRole,
    choice: usize,
    typed_id: String,
    shown_id: Option<String>,
    code: Option<String>,
    done: bool,
    stages: Option<std::sync::mpsc::Receiver<LinkStage>>,
    confirm: Option<std::sync::mpsc::Sender<()>>,
    notice: Option<(String, bool)>,
}

impl LinkForm {
    const CHOICES: usize = 2;

    fn choosing() -> Self {
        Self {
            role: LinkRole::Choosing,
            choice: 0,
            typed_id: String::new(),
            shown_id: None,
            code: None,
            done: false,
            stages: None,
            confirm: None,
            notice: None,
        }
    }

    fn running(&self) -> bool {
        self.stages.is_some() && !self.done
    }
}

#[derive(Default, Clone)]
pub(crate) struct Discovered {
    name: String,
    base_url: String,
}

#[derive(Default)]
pub(crate) struct AddServer {
    name: String,
    address: String,
    api_key: String,
    // Asked once the probe has said the address is a Whelk Server: the
    // directory the agent may read and write. Without it every conversation
    // on the row opens as plain chat, and the arm form is the only other
    // place that asks.
    workspace: String,
    cloud_key: String,
    cloud: bool,
    asking_workspace: Option<Probed>,
    field: usize,
    problem: Option<String>,
    first_run: bool,
    // A pasted pairing code or whelk:// link. A roster code (whelk://pair)
    // adds the servers it names; a seat invite (whelk://seat) opens the seat
    // join. This closes the terminal client's roster-pairing gap (tenet 5).
    code: String,
    pairing: Option<(
        whelk_core::pairing::PairingCode,
        std::sync::mpsc::Receiver<std::collections::HashSet<String>>,
    )>,
    probe: Option<std::sync::mpsc::Receiver<Result<Probed, String>>>,
    /// The row being edited, when this form edits rather than adds. Its id
    /// and creation time are kept; its key is kept unless a new one is
    /// typed; its workspace and default model are the form's to change.
    existing: Option<whelk_record::store::Server>,
    /// The default model, asked when editing: a name the probe lists.
    model: String,
    /// Opened from the Servers list, so saving returns there.
    from_list: bool,
    discovery: Option<std::sync::mpsc::Receiver<Vec<Discovered>>>,
    discovered: Vec<Discovered>,
}

impl AddServer {
    const FIELDS: usize = 3;
    const WORKSPACE_FIELD: usize = 3;
    const EDIT_FIELDS: usize = 5;

    fn editing(existing: whelk_record::store::Server) -> Self {
        AddServer {
            name: existing.name.clone(),
            address: existing.base_url.clone(),
            workspace: existing.workspace.clone().unwrap_or_default(),
            model: existing.default_model.clone().unwrap_or_default(),
            existing: Some(existing),
            from_list: true,
            ..AddServer::default()
        }
    }

    fn field_count(&self) -> usize {
        if self.existing.is_some() {
            Self::EDIT_FIELDS
        } else if self.asking_workspace.is_some() {
            Self::FIELDS + 1
        } else if self.first_run {
            // address, name, api key, cloud key, paste-a-code
            Self::FIELDS + 2
        } else {
            // address, name, api key, paste-a-code
            Self::FIELDS + 1
        }
    }

    fn offers_cloud_key(&self) -> bool {
        self.first_run && self.existing.is_none() && self.asking_workspace.is_none()
    }

    /// The add path (not editing, not asking for a workspace) ends with a
    /// paste-a-code field. It is the last field, so the address stays field 0.
    fn has_code_field(&self) -> bool {
        self.existing.is_none() && self.asking_workspace.is_none()
    }

    fn code_field(&self) -> Option<usize> {
        self.has_code_field().then(|| self.field_count() - 1)
    }

    fn current(&mut self) -> &mut String {
        if self.code_field() == Some(self.field) {
            return &mut self.code;
        }
        match self.field {
            0 => &mut self.address,
            1 => &mut self.name,
            2 => &mut self.api_key,
            3 if self.offers_cloud_key() => &mut self.cloud_key,
            3 => &mut self.workspace,
            _ => &mut self.model,
        }
    }

    fn base_url(&self) -> Option<String> {
        whelk_core::address::usable(&self.address)
    }

    fn cloud_key_probe_target(&self) -> Option<(&'static str, String)> {
        let key = self.cloud_key.trim();
        (self.offers_cloud_key() && self.base_url().is_none() && !key.is_empty())
            .then(|| (ANTHROPIC_BASE, key.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartnerField {
    Partner,
    Rate,
    Expires,
    Renewable,
    Models,
    Grants,
}

type PartnerAnswer<T> = Option<std::sync::mpsc::Receiver<Result<T, String>>>;

pub(crate) struct PartnerForm {
    server: whelk_record::store::Server,
    partner: String,
    rate: String,
    expires_hours: String,
    renewable: bool,
    field: PartnerField,
    models: Vec<whelk_server_client::ServedModel>,
    picked: std::collections::HashSet<usize>,
    cursor: usize,
    problem: Option<String>,
    loading:
        Option<std::sync::mpsc::Receiver<Result<Vec<whelk_server_client::ServedModel>, String>>>,
    minting: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    grant: Option<String>,
    grants: Vec<whelk_server_client::RenewableGrant>,
    grant_cursor: usize,
    confirm_revoke: Option<usize>,
    grants_loading: PartnerAnswer<Vec<whelk_server_client::RenewableGrant>>,
    revoking: PartnerAnswer<()>,
}

impl PartnerForm {
    fn text_field(&mut self) -> Option<&mut String> {
        match self.field {
            PartnerField::Partner => Some(&mut self.partner),
            PartnerField::Rate => Some(&mut self.rate),
            PartnerField::Expires => Some(&mut self.expires_hours),
            PartnerField::Renewable | PartnerField::Models | PartnerField::Grants => None,
        }
    }

    fn next_field(&mut self, forward: bool) {
        let order = [
            PartnerField::Partner,
            PartnerField::Rate,
            PartnerField::Expires,
            PartnerField::Renewable,
            PartnerField::Models,
            PartnerField::Grants,
        ];
        let at = order.iter().position(|f| *f == self.field).unwrap_or(0);
        let len = order.len();
        self.field = if forward {
            order[(at + 1) % len]
        } else {
            order[(at + len - 1) % len]
        };
    }

    fn token(&self) -> Option<String> {
        if self.server.has_api_key {
            whelk_record::key::server_key(&self.server.id)
                .ok()
                .flatten()
        } else {
            None
        }
    }

    fn load_grants(&mut self) {
        let (base, token) = (self.server.base_url.clone(), self.token());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = whelk_server_client::renewable_partner_grants(&base, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(answer);
        });
        self.grants_loading = Some(receiver);
    }

    fn revoke_confirmed(&mut self) {
        let Some(index) = self.confirm_revoke.take() else {
            return;
        };
        let Some(grant) = self.grants.get(index) else {
            return;
        };
        let (base, token, id) = (self.server.base_url.clone(), self.token(), grant.id.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = whelk_server_client::revoke_partner_grant(&base, token.as_deref(), &id)
                .map_err(|end| {
                    end.said()
                        .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
                });
            let _ = sender.send(answer);
        });
        self.revoking = Some(receiver);
    }

    fn drain_grants(&mut self) -> bool {
        let mut changed = false;
        if let Some(answer) = self.grants_loading.as_ref().map(|r| r.try_recv()) {
            match answer {
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Ok(Ok(grants)) => {
                    self.grant_cursor = self.grant_cursor.min(grants.len().saturating_sub(1));
                    self.grants = grants;
                    self.grants_loading = None;
                    changed = true;
                }
                Ok(Err(problem)) => {
                    self.problem = Some(problem);
                    self.grants_loading = None;
                    changed = true;
                }
                Err(_) => {
                    self.problem = Some("The renewable grants could not be read.".to_string());
                    self.grants_loading = None;
                    changed = true;
                }
            }
        }
        if let Some(answer) = self.revoking.as_ref().map(|r| r.try_recv()) {
            match answer {
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Ok(Ok(())) => {
                    self.revoking = None;
                    self.load_grants();
                    changed = true;
                }
                Ok(Err(problem)) => {
                    self.problem = Some(problem);
                    self.revoking = None;
                    changed = true;
                }
                Err(_) => {
                    self.problem = Some("The revoke did not finish. Try again.".to_string());
                    self.revoking = None;
                    changed = true;
                }
            }
        }
        changed
    }

    fn grants_key(&mut self, code: KeyCode) {
        if self.confirm_revoke.is_some() {
            if code == KeyCode::Char('y') {
                self.revoke_confirmed();
            } else {
                self.confirm_revoke = None;
            }
            return;
        }
        match code {
            KeyCode::Up => self.grant_cursor = self.grant_cursor.saturating_sub(1),
            KeyCode::Down => {
                self.grant_cursor =
                    (self.grant_cursor + 1).min(self.grants.len().saturating_sub(1));
            }
            KeyCode::Delete | KeyCode::Backspace
                if self.grant_cursor < self.grants.len() && self.revoking.is_none() =>
            {
                self.confirm_revoke = Some(self.grant_cursor);
            }
            _ => {}
        }
    }

    fn scope(&self) -> Result<(Vec<String>, u32, i64), String> {
        let partner = self.partner.trim();
        if partner.is_empty() {
            return Err("Name the partner app this grant is for.".to_string());
        }
        let models: Vec<String> = self
            .picked
            .iter()
            .filter_map(|index| self.models.get(*index).map(|model| model.id.clone()))
            .collect();
        if models.is_empty() {
            return Err("Pick at least one model the partner may call.".to_string());
        }
        let rate: u32 = self.rate.trim().parse().map_err(|_| {
            "The rate is a whole number of calls a minute, or 0 for no limit.".to_string()
        })?;
        let hours: i64 = self
            .expires_hours
            .trim()
            .parse()
            .map_err(|_| "The expiry is a whole number of hours.".to_string())?;
        if hours <= 0 {
            return Err("The expiry is a whole number of hours, at least 1.".to_string());
        }
        if hours > 720 {
            return Err("A grant lasts 720 hours (30 days) at most.".to_string());
        }
        Ok((models, rate, hours * 3600))
    }
}

fn qr_lines(text: &str) -> Vec<String> {
    let Some(code) = whelk_core::qr::qr_modules(text.to_string()) else {
        return Vec::new();
    };
    let width = code.width as usize;
    let quiet = 4;
    let side = width + quiet * 2;
    let dark = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= quiet + width || y >= quiet + width {
            return false;
        }
        code.dark[(y - quiet) * width + (x - quiet)]
    };
    let mut lines = Vec::new();
    let mut y = 0;
    while y < side {
        let mut line = String::new();
        for x in 0..side {
            let top = dark(x, y);
            let bottom = y + 1 < side && dark(x, y + 1);
            line.push(match (top, bottom) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }
        lines.push(line);
        y += 2;
    }
    lines
}

pub(crate) struct Picker<T> {
    rows: Vec<T>,
    selected: usize,
    failed: bool,
    naming: Option<String>,
}

impl<T> Picker<T> {
    fn new(rows: Result<Vec<T>, whelk_record::store::StoreError>) -> Self {
        match rows {
            Ok(rows) => Picker {
                rows,
                selected: 0,
                failed: false,
                naming: None,
            },
            Err(_) => Picker {
                rows: Vec::new(),
                selected: 0,
                failed: true,
                naming: None,
            },
        }
    }

    fn move_by(&mut self, by: isize) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        self.selected = match by {
            by if by < 0 => self.selected.saturating_sub(by.unsigned_abs()),
            by => (self.selected + by as usize).min(last),
        };
    }

    fn current(&self) -> Option<&T> {
        self.rows.get(self.selected)
    }
}

pub(crate) struct Connectors {
    session: ArmedTarget,
    /// Read from the server's catalog, with no session: what it offers,
    /// which a plain conversation can see but not turn on (RD-896).
    read_only: bool,
    rows: Vec<whelk_server_client::Connector>,
    asked: bool,
    unreadable: usize,
    selected: usize,
    pending: std::collections::HashMap<String, bool>,
    answers: std::sync::mpsc::Receiver<ConnectorAnswer>,
    sender: std::sync::mpsc::Sender<ConnectorAnswer>,
    failed: bool,
    mcp: Vec<whelk_server_client::NamedMcpServer>,
    mcp_problem: Option<String>,
}

#[derive(Clone)]
pub(crate) struct ArmedTarget {
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    session_id: String,
}

enum ConnectorAnswer {
    Catalog(whelk_server_client::ConnectorCatalog),
    Refused(String, String),
    Unreadable(String),
    AuthLink(String, Result<String, String>),
    Access(String, Result<String, String>),
    Mcp(Result<Vec<whelk_server_client::NamedMcpServer>, String>),
}

type MentionAnswer = Option<(String, Vec<String>, u32)>;

pub(crate) struct Mentions {
    target: String,
    candidates: Vec<String>,
    total: u32,
    selected: usize,
    asking: bool,
    failed: bool,
    answers: Option<std::sync::mpsc::Receiver<MentionAnswer>>,
}

struct Turn {
    conversation: String,
    cloud: bool,
    updates: std::sync::mpsc::Receiver<Update>,
    waiting: bool,
    supersedes: Option<String>,
}

struct TerminalGuard {
    enhanced: bool,
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.enhanced {
            let _ = stdout().execute(crossterm::event::PopKeyboardEnhancementFlags);
        }
        let _ = disable_raw_mode();
        let _ = stdout().execute(DisableBracketedPaste);
        let _ = stdout().execute(LeaveAlternateScreen);
    }
}

pub fn run() -> Result<(), Problem> {
    let record = Record::open()?;
    let conversations = record.conversations()?;
    let ledger = theme::appearance(
        std::env::var("WHELK_APPEARANCE").ok().as_deref(),
        std::env::var("COLORFGBG").ok().as_deref(),
    );
    let mut app = App {
        record,
        ledger,
        conversations,
        selected: 0,
        transcript: whelk_core::projection::TranscriptState::default(),
        typed: String::new(),
        caret: None,
        approval_focus: false,
        aborting: None,
        notice: None,
        model_gap: None,
        backfilling: Vec::new(),
        netting: None,
        streaming: None,
        arriving: Vec::new(),
        overlay: None,
        picker: None,
        pending: Vec::new(),
        sending: None,
        follow_up_send: None,
        commanding: None,
        answering: None,
        responding_option: None,
        rewinding: None,
        transcript_rows: std::cell::RefCell::new(Vec::new()),
        brain_seen: std::cell::RefCell::new(Vec::new()),
        live: None,
        armed: std::collections::HashMap::new(),
        watching: None,
        arming: std::collections::HashMap::new(),
        needs_you: std::collections::HashSet::new(),
        transcript_scroll: None,
        transcript_bottom: 0,
        transcript_page: 0,
        tool_focus: None,
        seat_renew: None,
        tool_cards: std::cell::RefCell::new(std::collections::HashMap::new()),
        prose_streams: std::cell::RefCell::new(std::collections::HashMap::new()),
        answered: std::collections::HashMap::new(),
        recording: None,
        transcribing: None,
        meeting: None,
        meeting_transcribing: None,
        first_answer: None,
        retry_at: None,
        cloud_answered: std::collections::HashSet::new(),
        move_offer: whelk_server_client::move_offer::MoveOffer::default(),
        footer_detail: false,
        sync: None,
        sync_invite: None,
        sync_invite_probe: None,
        away: None,
        away_probe: None,
        policy_fetch: None,
        policy_roots: whelk_core::managed_policy::managed_policy_roots(),
    };
    app.refresh_sync_worker();
    app.start_sync_invite_probe();
    app.start_away_probe();
    app.first_answer = app.stored(crate::tuck::FIRST_ANSWER_KEY);
    app.ledger.diff = app.stored_diff_palette();
    whelk_server_client::apply_unit_system(app.stored(whelk_core::unit_system::UNIT_SYSTEM_KEY));
    app.load_selected();
    app.check_model_gap();
    app.resume_armed();
    app.backfill_missing_models();
    app.offer_first_server();
    app.renew_seat_on_start();
    app.apply_retention_now();
    app.refresh_managed_policy();

    enable_raw_mode()
        .map_err(|error| Problem(format!("this terminal refused raw mode: {error}")))?;
    let mut guard = TerminalGuard { enhanced: false };
    stdout().execute(EnterAlternateScreen).map_err(|error| {
        Problem(format!(
            "this terminal refused an alternate screen: {error}"
        ))
    })?;
    // A pasted stack trace arrives as one event rather than a keystroke per
    // character, so a newline in it is text and not Enter. A terminal that
    // does not support it simply keeps delivering keys.
    let _ = stdout().execute(EnableBracketedPaste);
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        guard.enhanced = stdout()
            .execute(crossterm::event::PushKeyboardEnhancementFlags(
                crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES,
            ))
            .is_ok();
    }
    let backend = ratatui::backend::CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(backend)
        .map_err(|error| Problem(format!("the screen could not be prepared: {error}")))?;

    // The screen is drawn when something changed: a key, a paste, a resize,
    // or a worker's answer. An idle tick draws nothing, where it used to
    // rebuild and diff the frame twenty times a second.
    let mut dirty = true;
    loop {
        if dirty {
            terminal
                .draw(|frame| draw(frame, &mut app))
                .map_err(|error| Problem(format!("the screen could not be drawn: {error}")))?;
            dirty = false;
        }
        dirty |= app.drain_workers();
        if event::poll(TICK).map_err(|error| Problem(format!("the keyboard stopped: {error}")))? {
            match event::read()
                .map_err(|error| Problem(format!("the keyboard stopped: {error}")))?
            {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if app.key(key.code, key.modifiers) {
                        return Ok(());
                    }
                    dirty = true;
                }
                Event::Paste(text) => {
                    app.paste(&text);
                    dirty = true;
                }
                Event::Resize(_, _) => dirty = true,
                _ => {}
            }
        }
    }
}

fn chat_history(messages: &[whelk_core::projection::TranscriptMessage]) -> Vec<(Role, String)> {
    messages
        .iter()
        .map(|message| (message.role, prose(message)))
        .filter(|(_, text)| !text.trim().is_empty())
        .collect()
}

fn stamped(json: String, supersedes: &Option<String>) -> String {
    match supersedes {
        Some(replaced) => whelk_core::retry::stamp_supersedes(json, replaced),
        None => json,
    }
}

fn prose(message: &whelk_core::projection::TranscriptMessage) -> String {
    message
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|it| it.as_millis() as i64)
        .unwrap_or(0)
}

fn tail_stop_row(reason: whelk_core::session_tail::TailStopReason) -> (String, String) {
    let event = whelk_core::session_tail::tail_stopped_event_json(reason);
    let kind = serde_json::from_str::<serde_json::Value>(&event)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|it| it.as_str())
                .map(String::from)
        })
        .unwrap_or_else(|| "unknown".to_string());
    (kind, event)
}

fn draw(frame: &mut Frame, app: &mut App) {
    let ledger = app.ledger;
    let offer = app.notice.is_none() && app.overlay.is_none() && app.move_offer_shows();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(if app.notice.is_some() || offer { 2 } else { 0 }),
            Constraint::Length(composer_height(app)),
        ])
        .split(frame.area());
    draw_status(frame, rows[0], app);
    let rows = &rows[1..];
    let measured = match (&app.overlay, &app.picker) {
        (Some(Overlay::Palette(palette)), _) => {
            draw_palette(frame, rows[0], app, palette);
            None
        }
        (Some(Overlay::Search(search)), _) => {
            draw_search(frame, rows[0], app, search);
            None
        }
        (Some(Overlay::Connectors(connectors)), _) => {
            draw_connectors(frame, rows[0], app, connectors);
            None
        }
        (Some(Overlay::Presets(picker)), _) => {
            draw_presets(frame, rows[0], app, picker);
            None
        }
        (Some(Overlay::Projects(picker)), _) => {
            draw_projects(frame, rows[0], app, picker);
            None
        }
        (Some(Overlay::AddServer(form)), _) => {
            draw_add_server(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Servers(panel)), _) => {
            draw_servers(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Arm(form)), _) => {
            draw_arm(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Correct(form)), _) => {
            draw_correct(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Seat(panel)), _) => {
            draw_seat(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Sync(panel)), _) => {
            draw_sync(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Devices(panel)), _) => {
            draw_devices(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Skills(panel)), _) => {
            draw_skills(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::LinkDevice(form)), _) => {
            draw_link_device(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Partner(form)), _) => {
            draw_partner(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Archive(panel)), _) => {
            draw_archive(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Artifacts(panel)), _) => {
            draw_artifacts(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Documents(panel)), _) => {
            documents::draw_documents(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Agents(panel)), _) => {
            agents::draw_agents(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Board(panel)), _) => {
            board::draw_board(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Sessions(panel)), _) => {
            draw_sessions(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Trace(panel)), _) => {
            trace::draw_trace(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Waiting(panel)), _) => {
            draw_waiting(frame, rows[0], app, panel);
            None
        }
        (Some(Overlay::Rename(form)), _) => {
            draw_rename(frame, rows[0], app, form);
            None
        }
        (Some(Overlay::Confirm(_, question)), _) => {
            draw_confirm(frame, rows[0], app, question);
            None
        }
        (Some(Overlay::About { scroll }), _) => {
            draw_about(frame, rows[0], app, *scroll);
            None
        }
        (Some(Overlay::Changes(panel)), _) => {
            panel.draw(frame, rows[0], app.ledger);
            None
        }
        (Some(Overlay::Tools(panel)), _) => {
            panel.draw(frame, rows[0], app.ledger);
            None
        }
        (Some(Overlay::ConnectorSetup(panel)), _) => {
            panel.draw(frame, rows[0], app.ledger);
            None
        }
        (Some(Overlay::McpServers(panel)), _) => {
            panel.draw(frame, rows[0], app.ledger);
            None
        }
        (Some(Overlay::Health(panel)), _) => {
            panel.draw(frame, rows[0], app.ledger);
            None
        }
        (Some(Overlay::Council(panel)), _) => {
            draw_council(frame, rows[0], app, panel);
            None
        }
        (None, Some(picker)) => {
            draw_picker(frame, rows[0], app, picker);
            None
        }
        (None, None) => Some(draw_transcript(frame, rows[0], app)),
    };
    if let Some((bottom, page)) = measured {
        app.transcript_bottom = bottom;
        app.transcript_page = page;
    }
    if let Some((sentence, failed)) = &app.notice {
        let color = if *failed {
            ledger.failure
        } else {
            ledger.secondary
        };
        frame.render_widget(
            Paragraph::new(sentence.as_str())
                .style(Style::default().fg(color))
                .wrap(Wrap { trim: true }),
            rows[1],
        );
    }
    if offer {
        frame.render_widget(
            Paragraph::new(move_offer_line())
                .style(Style::default().fg(ledger.secondary))
                .wrap(Wrap { trim: true }),
            rows[1],
        );
    }
    draw_composer(frame, rows[2], app);
}

fn list_scroll_offset(
    header_lines: u16,
    lines_per_item: u16,
    selected: usize,
    area_height: u16,
) -> u16 {
    let inside = area_height.saturating_sub(2);
    let selected_line = header_lines + (selected as u16).saturating_mul(lines_per_item);
    selected_line
        .saturating_add(lines_per_item)
        .saturating_sub(inside.max(1))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn fold_sentence(error: whelk_sync_fold::FoldError) -> String {
    use whelk_server_client::sync::SyncError;
    use whelk_sync_fold::FoldError;
    match error {
        FoldError::Sync(SyncError::Transport(end)) => whelk_server_client::sentence_for_end(&end),
        FoldError::Sync(SyncError::KeyInvalid) => {
            "This device's sync key is the wrong length, so it cannot sync. Link this device \
             again to receive a valid key."
                .to_string()
        }
        FoldError::Store(error) => {
            format!("This device's record could not be read for sync. Try again. ({error})")
        }
    }
}

fn link_sentence(error: whelk_sync_fold::link::LinkError) -> String {
    use whelk_sync_fold::link::LinkError;
    match error {
        LinkError::Transport(end) => whelk_server_client::sentence_for_end(&end),
        LinkError::Crypto => {
            "The two devices could not agree on a key. Start the link again on both.".to_string()
        }
        LinkError::OutOfOrder => {
            "The pairing steps arrived out of order. Start the link again on both.".to_string()
        }
        LinkError::TimedOut => {
            "The other device did not answer in time. Start the link again on both.".to_string()
        }
    }
}

fn artifact_filename(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !slug.is_empty() && !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "whelk-artifact.html".to_string()
    } else {
        format!("{trimmed}.html")
    }
}

fn hairline<'a>(ledger: Ledger, title: &'a str) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ledger.hairline))
        .title(Span::styled(title, Style::default().fg(ledger.secondary)))
}

fn mention_badge(snapshot: &whelk_core::event::ContextSnapshot) -> String {
    let limit = snapshot_limit_sentence(snapshot.limit);
    if limit.is_empty() {
        format!("@{} · {} file(s)", snapshot.mention, snapshot.files.len())
    } else {
        format!(
            "@{} · {} file(s) · {limit}",
            snapshot.mention,
            snapshot.files.len()
        )
    }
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

fn command_refusal_sentence(
    refusal: whelk_core::composer::CommandRefusal,
    args: &[String],
) -> String {
    use whelk_core::composer::CommandRefusal as Refusal;
    let first = args.first().map(String::as_str).unwrap_or("");
    match refusal {
        Refusal::UnknownCommand => {
            format!(
                "there is no /{first} command. \
                 There are /loop, /stop, /model, /effort, /spend, /folder and /net."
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

pub(crate) fn broken_seal_notice(sentence: &str) -> String {
    format!(
        "{sentence} {} Press ^K to export it as is, or to start a new sealed chat from \
         here.",
        whelk_core::seal::seal_meaning_sentence()
    )
}

pub(crate) fn broken_seal_sentence(record: &Record, conversation_id: &str) -> Option<String> {
    let report = record.store.seal_report(conversation_id).ok()?;
    whelk_core::seal::broken_sentence(&report)
}

#[cfg(test)]
mod render_cost;

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::projection::TranscriptMessage;

    #[test]
    fn a_dsh_server_reads_as_the_deepseek_harness() {
        assert_eq!(
            server_kind_word(whelk_record::store::KIND_WHELK_HUB),
            "Whelk Server"
        );
        assert_eq!(
            server_kind_word(whelk_record::store::KIND_ACP_DSH),
            "DeepSeek Harness",
            "an acp_dsh server reads with the human label Apple shows in the armed header"
        );
        assert_eq!(
            server_kind_word(whelk_record::store::KIND_OPENAI_COMPAT),
            "model server"
        );
    }

    #[test]
    fn a_first_run_cloud_key_with_no_address_probes_anthropic_directly() {
        let mut form = AddServer {
            first_run: true,
            cloud_key: "  sk-ant-test  ".to_string(),
            ..AddServer::default()
        };
        assert_eq!(
            form.cloud_key_probe_target(),
            Some((ANTHROPIC_BASE, "sk-ant-test".to_string())),
            "a typed cloud key with no address probes Anthropic, trimmed"
        );

        form.cloud_key = "   ".to_string();
        assert_eq!(
            form.cloud_key_probe_target(),
            None,
            "a blank cloud key is nothing to probe"
        );

        form.cloud_key = "sk-ant-test".to_string();
        form.address = "http://127.0.0.1:41235".to_string();
        assert_eq!(
            form.cloud_key_probe_target(),
            None,
            "a typed address is the thing to probe, not the key"
        );

        let edit = AddServer {
            cloud_key: "sk-ant-test".to_string(),
            ..AddServer::default()
        };
        assert_eq!(
            edit.cloud_key_probe_target(),
            None,
            "outside first run the cloud-key field is not offered"
        );
    }

    #[test]
    fn order_servers_lists_whelk_first_then_direct_then_agent_backends() {
        use whelk_record::store::{
            KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE,
            KIND_PI, KIND_WHELK_HUB,
        };
        fn row(kind: &str) -> whelk_record::store::Server {
            whelk_record::store::Server {
                id: kind.to_string(),
                name: kind.to_string(),
                base_url: "http://host.local:41235".to_string(),
                kind: kind.to_string(),
                dialect: "generic".to_string(),
                default_model: None,
                has_api_key: false,
                workspace: None,
                cached_models_json: None,
                shared_from: None,
                created_at: 1,
            }
        }
        let scrambled = vec![
            row(KIND_ACP_DSH),
            row(KIND_PI),
            row(KIND_ANTHROPIC),
            row(KIND_WHELK_HUB),
            row(KIND_OPENAI_COMPAT),
            row(KIND_OPENCODE),
            row(KIND_ON_DEVICE),
        ];
        let ordered = order_servers(scrambled);
        assert_eq!(
            ordered.first().expect("a row").kind,
            KIND_WHELK_HUB,
            "a Whelk Server leads the list"
        );
        assert_eq!(
            ordered.last().expect("a row").kind,
            KIND_ACP_DSH,
            "the harness sits last"
        );
        let ranks: Vec<u8> = ordered.iter().map(|s| server_order_rank(&s.kind)).collect();
        assert!(
            ranks.windows(2).all(|pair| pair[0] <= pair[1]),
            "the list runs Whelk Server, then a direct chat endpoint, then an agent backend"
        );
    }

    #[test]
    fn the_servers_panel_lists_every_kind_with_its_label_for_a_populated_roster() {
        use whelk_record::store::{
            KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE,
            KIND_PI, KIND_WHELK_HUB,
        };
        fn row(kind: &str) -> whelk_record::store::Server {
            whelk_record::store::Server {
                id: kind.to_string(),
                name: format!("{kind} row"),
                base_url: "http://host.local:41235".to_string(),
                kind: kind.to_string(),
                dialect: "generic".to_string(),
                default_model: None,
                has_api_key: false,
                workspace: None,
                cached_models_json: None,
                shared_from: None,
                created_at: 1,
            }
        }
        let kinds = [
            KIND_WHELK_HUB,
            KIND_ANTHROPIC,
            KIND_OPENAI_COMPAT,
            KIND_ON_DEVICE,
            KIND_OPENCODE,
            KIND_PI,
            KIND_ACP_DSH,
        ];
        let ordered = order_servers(kinds.iter().copied().map(row).collect());
        assert_eq!(
            ordered.first().expect("a row").kind,
            KIND_WHELK_HUB,
            "the one Servers panel leads with a Whelk Server"
        );
        for server in &ordered {
            assert!(
                !server_kind_word(&server.kind).is_empty(),
                "each row in the populated panel carries a kind label, but {} had none",
                server.kind
            );
        }
        let labels: std::collections::BTreeSet<&str> =
            kinds.iter().copied().map(server_kind_word).collect();
        assert_eq!(
            labels.len(),
            kinds.len(),
            "each kind reads with its own label in the one panel"
        );
    }

    #[test]
    fn a_locked_shared_roster_groups_by_team_and_hides_add() {
        use whelk_record::store::{KIND_OPENAI_COMPAT, KIND_WHELK_HUB};
        fn shared_row(name: &str, kind: &str, team: Option<&str>) -> whelk_record::store::Server {
            whelk_record::store::Server {
                id: name.to_string(),
                name: name.to_string(),
                base_url: "http://host.local:41235".to_string(),
                kind: kind.to_string(),
                dialect: "generic".to_string(),
                default_model: None,
                has_api_key: false,
                workspace: None,
                cached_models_json: None,
                shared_from: team.map(str::to_string),
                created_at: 1,
            }
        }
        let roster = vec![
            shared_row("Beta One", KIND_WHELK_HUB, Some("Beta")),
            shared_row("Home", KIND_WHELK_HUB, None),
            shared_row("Acme Chat", KIND_OPENAI_COMPAT, Some("Acme")),
            shared_row("Acme Server", KIND_WHELK_HUB, Some("Acme")),
        ];

        let unlocked = servers_sections(roster.clone(), false);
        assert!(
            unlocked.can_add,
            "an unlocked roster keeps the Add a server action"
        );

        let locked = servers_sections(roster, true);
        assert!(
            !locked.can_add,
            "a locked roster hides the Add a server action"
        );
        assert_eq!(
            locked.personal.len(),
            1,
            "the personal list holds the one un-shared server"
        );
        assert_eq!(
            locked.personal[0].name, "Home",
            "the personal server is the un-shared one"
        );
        let teams: Vec<&str> = locked
            .shared_by_team
            .iter()
            .map(|(team, _)| team.as_str())
            .collect();
        assert_eq!(
            teams,
            ["Acme", "Beta"],
            "each shared team gets its own group, sorted by team name"
        );
        let acme = &locked.shared_by_team[0].1;
        assert_eq!(acme.len(), 2, "the Acme group holds both of its servers");
        assert_eq!(
            acme[0].kind, KIND_WHELK_HUB,
            "a Whelk Server leads the group, the same order the one list uses"
        );
    }

    #[test]
    fn a_connector_tier_shows_a_label_only_when_known() {
        assert_eq!(connector_tier_label("unsigned"), Some("Unsigned"));
        assert_eq!(connector_tier_label("community"), Some("Community"));
        assert_eq!(connector_tier_label("verified"), Some("Verified"));
        assert_eq!(
            connector_tier_label("platinum"),
            None,
            "an unknown tier is dropped rather than printed raw, the way every other client hides it"
        );
    }

    #[test]
    fn a_tool_call_summary_comes_from_the_core() {
        let summary = |name, args| whelk_core::tool_summary::describe_tool_args(name, args).summary;
        assert_eq!(
            summary("bash", r#"{"command":"cargo test -p whelk-server"}"#).as_deref(),
            Some("cargo test -p whelk-server")
        );
        assert_eq!(
            summary("edit_file", r#"{"path":"src/http.rs","old":"a","new":"b"}"#).as_deref(),
            Some("src/http.rs")
        );
        assert_eq!(
            summary("search", r#"{"query":"endpoint"}"#).as_deref(),
            Some("endpoint")
        );
        assert_eq!(summary("mystery", r#"{"x":1}"#), None);
    }

    #[test]
    fn a_brain_recall_renders_as_an_org_answer_with_its_sources() {
        let answer = whelk_core::brain::BrainAnswer {
            facts: vec![whelk_core::brain::BrainFact {
                id: "3f2a9c1d".into(),
                text: "The train cuts on the 1st.".into(),
                label: "open".into(),
                valid_at: None,
                invalid_at: None,
                confidence: None,
                sources: vec![whelk_core::brain::BrainSource {
                    source: "github".into(),
                    at: Some("2026-09-30T10:00:00Z".into()),
                    url: Some("https://github.com/acme/app/issues/2".into()),
                    ..Default::default()
                }],
            }],
            entities: Vec::new(),
            ..Default::default()
        };
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t1".into()),
            name: whelk_core::brain::RECALL.to_string(),
            arguments: "{}".to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some(whelk_core::brain::brain_result(&answer)),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let text: Vec<String> = tool_call_lines(&call, &theme::LIGHT, false)
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert_eq!(text[1].trim(), "Org brain, on your server");
        assert_eq!(text[2].trim(), "The train cuts on the 1st.");
        assert_eq!(text[3].trim(), "Current");
        assert_eq!(
            text[4].trim(),
            "github · 2026-09-30 · https://github.com/acme/app/issues/2"
        );
        assert!(!text.iter().any(|line| line.contains("org_brain")));

        let cited = brain_lines(&answer.facts, &[], true, false, None, &theme::LIGHT);
        assert_eq!(
            cited[0].spans[0].content.trim(),
            "Cited from the org brain, on your server"
        );
    }

    #[test]
    fn an_earlier_brain_fact_shows_its_day_range() {
        let fact = whelk_core::brain::BrainFact {
            id: "3f2a9c1d".into(),
            text: "The office was on Main Street.".into(),
            label: "address".into(),
            valid_at: Some("2024-01-05T09:00:00Z".into()),
            invalid_at: Some("2025-03-01T00:00:00Z".into()),
            confidence: None,
            sources: Vec::new(),
        };
        let lines = brain_lines(&[fact], &[], false, false, None, &theme::LIGHT);
        let text: Vec<String> = lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert_eq!(text[1].trim(), "The office was on Main Street.");
        assert_eq!(text[2].trim(), "2024-01-05 to 2025-03-01");
    }

    #[test]
    fn a_brain_abstain_shows_an_explicit_no_answer() {
        let lines = brain_lines(
            &[],
            &[],
            false,
            true,
            Some("No fact cleared the bar."),
            &theme::LIGHT,
        );
        let text: Vec<String> = lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert_eq!(text[0].trim(), "Org brain, on your server");
        assert_eq!(text[1].trim(), "No fact cleared the bar.");
        assert_eq!(text.len(), 2);
    }

    #[test]
    fn a_completed_tool_call_renders_its_command_and_output() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t1".into()),
            name: "bash".to_string(),
            arguments: r#"{"command":"uname -a"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some("Darwin arm64\nsecond line".to_string()),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let flatten = |focused: bool| {
            tool_call_lines(&call, &theme::LIGHT, focused)
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let text = flatten(false);
        assert!(text.contains("bash"), "{text}");
        assert!(text.contains("uname -a"), "{text}");
        assert!(text.contains("Darwin arm64"), "{text}");
    }

    #[test]
    fn a_card_shows_the_whole_result_and_marks_what_reached_the_model() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t1".into()),
            name: "scriptorium.task_query".to_string(),
            arguments: "{}".to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some(r#"{"items":[{"id":"WHK-1","body":"long"}]}"#.to_string()),
            parts: Vec::new(),
            model_view: Some(whelk_core::event::ModelView {
                fields: vec!["items.id".to_string()],
                file: Some(".whelk/results/s1-t1.txt".to_string()),
                redacted: vec![whelk_core::event::Redacted {
                    rule: "github-token".to_string(),
                    count: 1,
                }],
            }),
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let text: Vec<String> = tool_call_lines(&call, &theme::LIGHT, false)
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        let text = text.join("\n");
        assert!(text.contains("\"body\":\"long\""), "{text}");
        assert!(
            text.contains("Only these fields of the result reached the model.\n      items.id"),
            "{text}"
        );
        assert!(text.contains(".whelk/results/s1-t1.txt"), "{text}");
        assert!(
            text.contains(
                "removed text before the result reached the model.
      github-token: 1"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_delegate_call_lists_its_children_and_the_focused_card_names_the_keys() {
        let child =
            |id: &str, status, answer: Option<&str>| whelk_core::projection::ChildSessionView {
                session_id: id.to_string(),
                prompt: format!("audit {id}\nmore detail"),
                tools: vec!["read_file".to_string()],
                status,
                answer: answer.map(str::to_string),
                waiting: false,
            };
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t9".into()),
            name: "delegate".to_string(),
            arguments: String::new(),
            status: None,
            result: None,
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: vec![
                child("a", Some(ToolCallStatus::Completed), Some("a is clean")),
                child("b", None, None),
                whelk_core::projection::ChildSessionView {
                    waiting: true,
                    ..child("c", None, None)
                },
            ],
            revision: 0,
        };
        let flat = |focused: bool| {
            tool_call_lines(&call, &theme::LIGHT, focused)
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let resting = flat(false);
        assert!(
            resting.contains("audit a") && resting.contains("done"),
            "{resting}"
        );
        assert!(resting.contains("a is clean"), "{resting}");
        assert!(
            resting.contains("audit b") && resting.contains("working"),
            "{resting}"
        );
        assert!(
            resting.contains("audit c") && resting.contains("waiting for you"),
            "{resting}"
        );
        assert!(!resting.contains("more detail"), "{resting}");
        assert!(!resting.contains("Alt+"), "{resting}");
        let focused = flat(true);
        assert!(
            focused.contains("Alt+1") && focused.contains("Alt+2"),
            "{focused}"
        );
    }

    #[test]
    fn a_focused_tool_call_expands_its_full_output() {
        let mut result = String::new();
        for i in 0..30 {
            result.push_str(&format!("line {i}\n"));
        }
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t2".into()),
            name: "bash".to_string(),
            arguments: r#"{"command":"seq 30"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some(result),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let flat = |focused: bool| {
            tool_call_lines(&call, &theme::LIGHT, focused)
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let folded = flat(false);
        assert!(folded.contains("… more lines"), "{folded}");
        assert!(
            !folded.contains("line 29"),
            "folded hides the tail:\n{folded}"
        );
        let expanded = flat(true);
        assert!(
            expanded.contains("line 29"),
            "focused shows all:\n{expanded}"
        );
        assert!(!expanded.contains("more lines"), "{expanded}");
    }

    #[test]
    fn syntax_color_pins_to_the_shared_client_answer() {
        use whelk_core::highlight::TokenKind;
        let l = &theme::LIGHT;
        assert_eq!(
            syntax_color(TokenKind::Keyword, l),
            l.foreground,
            "a keyword is foreground, the answer Apple and Linux already give"
        );
        assert_ne!(
            syntax_color(TokenKind::Keyword, l),
            l.accent,
            "a keyword must never take the accent: the accent has a 2px budget"
        );
        for kind in [TokenKind::Str, TokenKind::Number] {
            let color = syntax_color(kind, l);
            assert_ne!(
                color, l.success,
                "{kind:?} must not take the success green: a code block is not a verdict"
            );
            assert_ne!(
                color, l.failure,
                "{kind:?} must not take the failure red: a code block is not a verdict"
            );
            assert_ne!(color, l.accent, "{kind:?} must not take the accent");
        }
        assert_eq!(syntax_color(TokenKind::Comment, l), l.secondary);
        assert_eq!(syntax_color(TokenKind::Type, l), l.secondary);
        assert_eq!(syntax_color(TokenKind::Plain, l), l.foreground);
    }

    #[test]
    fn a_nonzero_exit_survives_a_truncated_terminal_part() {
        let mut output = String::new();
        for i in 0..200 {
            output.push_str(&format!("build line {i}\n"));
        }
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t6".into()),
            name: "bash".to_string(),
            arguments: r#"{"command":"cargo build"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: None,
            parts: vec![whelk_core::event::ToolResultPart::Terminal {
                command: Some("cargo build".to_string()),
                output,
                exit_code: Some(101),
            }],
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let text: String = tool_call_lines(&call, &theme::LIGHT, false)
            .iter()
            .flat_map(|line| line.spans.iter().map(|s| s.content.as_ref()))
            .collect();
        assert!(
            text.contains("exit 101"),
            "the exit code is the load-bearing row and must survive truncation: {text}"
        );
        assert!(
            text.contains("more lines"),
            "the long output is folded: {text}"
        );
    }

    #[test]
    fn an_image_part_shows_a_placeholder_with_the_media_type_and_byte_size() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t13".into()),
            name: "screenshot".to_string(),
            arguments: "{}".to_string(),
            status: Some(ToolCallStatus::Completed),
            result: None,
            parts: vec![whelk_core::event::ToolResultPart::Image {
                media_type: "image/png".to_string(),
                data: "aGVsbG8=".to_string(),
            }],
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let text: String = tool_call_lines(&call, &theme::LIGHT, false)
            .iter()
            .flat_map(|line| line.spans.iter().map(|s| s.content.as_ref()))
            .collect();
        assert!(
            text.contains("[image image/png, 5 bytes]"),
            "the terminal cannot show an image inline, so it names the media type and size: {text}"
        );
    }

    fn tool_segment(id: &str) -> Segment {
        Segment::ToolCall(ToolCallView {
            id: whelk_core::event::ToolCallId(id.into()),
            name: "bash".to_string(),
            arguments: "{}".to_string(),
            status: Some(ToolCallStatus::Completed),
            result: None,
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        })
    }

    #[test]
    fn tab_focuses_the_newest_tool_then_steps_older_then_clears() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![
            tool_segment("a"),
            tool_segment("b"),
            tool_segment("c"),
        ])];
        let focused = |app: &App| app.tool_focus.as_ref().map(|id| id.0.clone());

        assert_eq!(focused(&app), None);
        app.focus_next_tool();
        assert_eq!(
            focused(&app).as_deref(),
            Some("c"),
            "starts at the newest call"
        );
        app.focus_next_tool();
        assert_eq!(focused(&app).as_deref(), Some("b"));
        app.focus_next_tool();
        assert_eq!(focused(&app).as_deref(), Some("a"));
        app.focus_next_tool();
        assert_eq!(focused(&app), None, "stepping past the oldest clears focus");
        app.focus_next_tool();
        assert_eq!(
            focused(&app).as_deref(),
            Some("c"),
            "then restarts at the newest"
        );
    }

    #[test]
    fn a_vanished_focus_falls_back_to_the_newest_tool() {
        let mut app = headless();
        app.tool_focus = Some(whelk_core::event::ToolCallId("gone".into()));
        app.transcript.messages = vec![message(vec![tool_segment("x")])];
        app.focus_next_tool();
        assert_eq!(
            app.tool_focus.as_ref().map(|id| id.0.clone()).as_deref(),
            Some("x"),
            "a focus on a call that left the transcript resets to the newest"
        );
    }

    #[test]
    fn a_work_turn_shows_its_activity_inline() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![
            Segment::Reasoning("READING THE TEST FIRST".to_string()),
            completed_call("t1", "SECRETOUTPUT"),
            Segment::Text("THEANSWER".to_string()),
        ])];
        let inline = rendered(&mut app, 80, 24);
        assert!(
            inline.contains("TOOLS: 1"),
            "the slim status header stays:\n{inline}"
        );
        assert!(
            inline.contains("READING THE TEST FIRST"),
            "the reasoning stays visible after the tool returns:\n{inline}"
        );
        assert!(
            inline.contains("uname"),
            "the tool call shows inline, not behind a key:\n{inline}"
        );
        assert!(
            inline.contains("THEANSWER"),
            "the final answer shows in the transcript:\n{inline}"
        );
        assert_eq!(last_answer(&app.transcript).as_deref(), Some("THEANSWER"));
    }

    #[test]
    fn an_armed_conversation_titles_from_its_first_message() {
        let mut app = headless();
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: "c1".to_string(),
                title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        app.conversations = app.record.conversations().expect("reads");
        app.selected = 0;
        app.transcript.messages = vec![message(vec![Segment::Text("a boundary".to_string())])];

        app.title_from_first_message("Fix the nightly build", &[]);
        assert_eq!(
            app.current().map(|it| it.title.clone()).as_deref(),
            Some("Fix the nightly build"),
            "an armed conversation with a non-empty transcript still names from its first message"
        );

        app.title_from_first_message("A later turn", &[]);
        assert_eq!(
            app.current().map(|it| it.title.clone()).as_deref(),
            Some("Fix the nightly build"),
            "a conversation that already has a title keeps it"
        );
    }

    #[test]
    fn the_model_gap_notice_shows_until_the_session_is_armed() {
        let mut app = headless();
        app.model_gap = Some("the server loads no model".to_string());
        let shown = route_offer_text(&app);
        assert!(
            shown.contains("the server loads no model"),
            "a model gap shows its notice: {shown}"
        );

        app.transcript
            .boundaries
            .push(whelk_core::projection::TranscriptBoundary {
                armed: true,
                harness: None,
                host: None,
                workspace: None,
                session_id: None,
                seeded_from_transcript: false,
                after_message_count: 0,
            });
        let hidden = route_offer_text(&app);
        assert!(
            !hidden.contains("the server loads no model"),
            "an armed session hides the model gap notice: {hidden}"
        );
    }

    fn route_offer_text(app: &App) -> String {
        app.route_offer_lines()
            .iter()
            .flat_map(|line| line.spans.iter())
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn completed_call(id: &str, result: &str) -> Segment {
        Segment::ToolCall(ToolCallView {
            id: whelk_core::event::ToolCallId(id.into()),
            name: "bash".to_string(),
            arguments: r#"{"command":"uname -a"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some(result.to_string()),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        })
    }

    fn card_key(id: &str) -> ToolCardKey {
        (
            whelk_core::event::MessageId("m1".into()),
            whelk_core::event::ToolCallId(id.into()),
        )
    }

    #[test]
    fn an_unchanged_tool_card_is_reused_between_frames() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![completed_call("t1", "Darwin arm64")])];
        let _ = rendered(&mut app, 80, 24);

        app.tool_cards
            .borrow_mut()
            .get_mut(&card_key("t1"))
            .expect("the first frame caches the rendered card")
            .lines = vec![Line::from("CACHEDMARKER")];

        // A wider screen rebuilds the transcript's lines (the wrap changed)
        // but not the card, whose inputs did not.
        let second = rendered(&mut app, 90, 24);
        assert!(
            second.contains("CACHEDMARKER"),
            "an unchanged call reuses its cached lines rather than re-highlighting:\n{second}"
        );
    }

    fn roster_row(app: &App, name: &str, kind: &str) -> whelk_record::store::Server {
        let server = whelk_record::store::Server {
            id: whelk_record::mint_server_id(),
            name: name.to_string(),
            base_url: "http://127.0.0.1:41235".to_string(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("old-model".to_string()),
            has_api_key: false,
            workspace: Some("/srv/work".to_string()),
            cached_models_json: whelk_record::store::models_json(&["old-model"]),
            shared_from: None,
            created_at: 1_700_000_000_000,
        };
        app.record
            .store
            .upsert_server(&server)
            .expect("row written");
        server
    }

    #[test]
    fn ctrl_n_lists_the_roster_and_opens_the_form_on_an_empty_one() {
        let mut app = headless();
        app.toggle_servers();
        assert!(
            matches!(app.overlay, Some(Overlay::AddServer(_))),
            "an empty roster has nothing to list, so ^N adds"
        );
        app.overlay = None;
        roster_row(&app, "Home", whelk_record::store::KIND_WHELK_HUB);
        app.toggle_servers();
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("Home"), "the row is listed:\n{screen}");
        assert!(
            screen.contains("Whelk Server") && screen.contains("in /srv/work"),
            "the row says what it is and where it works:\n{screen}"
        );
    }

    #[test]
    fn editing_a_server_keeps_its_identity_and_changes_what_was_typed() {
        let mut app = headless();
        let row = roster_row(&app, "Home", whelk_record::store::KIND_WHELK_HUB);
        app.toggle_servers();
        app.servers_key(KeyCode::Enter);
        let Some(Overlay::AddServer(form)) = &mut app.overlay else {
            panic!("Enter on a row opens it for editing");
        };
        assert_eq!(form.field_count(), AddServer::EDIT_FIELDS);
        form.name = "Studio".to_string();
        form.workspace = "/srv/other".to_string();
        form.model = "new-model".to_string();
        app.write_server(Probed {
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            models: vec!["new-model".to_string(), "old-model".to_string()],
        });
        let rows = app.record.store.servers().expect("readable");
        assert_eq!(rows.len(), 1, "an edit writes over the row, not beside it");
        let kept = &rows[0];
        assert_eq!(kept.id, row.id);
        assert_eq!(kept.created_at, row.created_at);
        assert_eq!(kept.name, "Studio");
        assert_eq!(kept.workspace.as_deref(), Some("/srv/other"));
        assert_eq!(kept.default_model.as_deref(), Some("new-model"));
        assert!(
            matches!(&app.overlay, Some(Overlay::Servers(panel)) if panel.notice.is_some()),
            "saving from the list returns to the list with a word"
        );
    }

    #[test]
    fn a_default_model_the_server_does_not_serve_is_refused() {
        let mut app = headless();
        roster_row(&app, "Home", whelk_record::store::KIND_OPENAI_COMPAT);
        app.toggle_servers();
        app.servers_key(KeyCode::Enter);
        if let Some(Overlay::AddServer(form)) = &mut app.overlay {
            form.model = "imaginary".to_string();
        }
        app.write_server(Probed {
            kind: whelk_record::store::KIND_OPENAI_COMPAT.to_string(),
            dialect: "generic".to_string(),
            models: vec!["real".to_string()],
        });
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open with the refusal");
        };
        let problem = form.problem.clone().expect("said");
        assert!(
            problem.contains("imaginary") && problem.contains("real"),
            "{problem}"
        );
        assert_eq!(
            app.record.store.servers().expect("readable")[0]
                .default_model
                .as_deref(),
            Some("old-model"),
            "nothing was written"
        );
    }

    #[test]
    fn removing_a_server_takes_two_presses() {
        let mut app = headless();
        roster_row(&app, "Home", whelk_record::store::KIND_WHELK_HUB);
        app.toggle_servers();
        app.servers_key(KeyCode::Char('d'));
        assert_eq!(app.record.store.servers().expect("readable").len(), 1);
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("press d again"), "{screen}");
        app.servers_key(KeyCode::Up);
        app.servers_key(KeyCode::Char('d'));
        assert_eq!(
            app.record.store.servers().expect("readable").len(),
            1,
            "another key in between starts over"
        );
        app.servers_key(KeyCode::Char('d'));
        assert!(
            app.record.store.servers().expect("readable").is_empty(),
            "the second d removes the row"
        );
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("was removed"), "{screen}");
    }

    #[test]
    fn a_command_in_flight_refuses_a_second_one() {
        let mut app = headless();
        let (_keep, receiver) = std::sync::mpsc::channel();
        app.commanding = Some(receiver);
        let refused = app.armed_session().expect_err("a second command waits");
        assert!(refused.contains("still in flight"), "{refused}");
        app.commanding = None;
        let refused = app.armed_session().expect_err("no armed conversation");
        assert!(refused.contains("no workspace"), "{refused}");
    }

    #[test]
    fn a_global_shortcut_waits_for_a_working_archive() {
        let mut app = headless();
        let (_keep, receiver) = std::sync::mpsc::channel();
        let mut panel = ArchivePanel::new();
        panel.working = Some(receiver);
        app.overlay = Some(Overlay::Archive(panel));
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(
            matches!(&app.overlay, Some(Overlay::Archive(panel)) if panel.working.is_some()),
            "^F over a working archive must not replace the panel and drop its receiver"
        );
        let (sentence, _) = app.notice.clone().expect("the refusal is said");
        assert!(sentence.contains("still working"), "{sentence}");
    }

    #[test]
    fn an_unchanged_message_is_not_rebuilt_between_frames() {
        let mut app = headless();
        app.transcript.messages = vec![
            message_with_id("m1", vec![completed_call("t1", "Darwin arm64")]),
            message_with_id("m2", vec![Segment::Text("first".into())]),
        ];
        let _ = rendered(&mut app, 80, 24);

        app.transcript_rows
            .borrow_mut()
            .get_mut(0)
            .expect("the first frame caches each message")
            .lines[0] = Line::from("TRANSCRIPTMARKER");

        app.transcript.messages[1] = message_with_id("m2", vec![Segment::Text("second".into())]);
        let second = rendered(&mut app, 80, 24);
        assert!(
            second.contains("TRANSCRIPTMARKER") && second.contains("second"),
            "a batch that changes one message reuses every other message's lines:\n{second}"
        );

        app.transcript.messages[0] =
            message_with_id("m1", vec![completed_call("t2", "Linux x86_64")]);
        let third = rendered(&mut app, 80, 24);
        assert!(
            !third.contains("TRANSCRIPTMARKER") && third.contains("Linux x86_64"),
            "a changed message rebuilds its lines:\n{third}"
        );
    }

    #[test]
    fn an_answer_keeps_its_line_breaks_and_its_markdown() {
        let mut app = headless();
        app.transcript.messages = vec![message_with_id(
            "m1",
            vec![Segment::Text(
                "# Plan\n\nFirst paragraph.\n\n- one\n- two\n\n```sh\nls -la\npwd\n```\n\n**done**"
                    .into(),
            )],
        )];
        let out = rendered(&mut app, 80, 30);
        let rows: Vec<&str> = out.lines().map(str::trim).collect();
        for expected in [
            "Plan",
            "First paragraph.",
            "\u{2022} one",
            "\u{2022} two",
            "ls -la",
            "pwd",
            "done",
        ] {
            assert!(
                rows.iter()
                    .any(|row| row.trim_matches('\u{2502}').trim() == expected),
                "{expected:?} sits on a row of its own:\n{out}"
            );
        }
        assert!(
            !out.contains("**done**"),
            "the markers are drawn as style:\n{out}"
        );
    }

    #[test]
    fn reasoning_an_error_and_an_approval_keep_their_line_breaks() {
        let mut app = headless();
        app.transcript.messages = vec![message_with_id(
            "m1",
            vec![Segment::Reasoning("look first\nthen act".into())],
        )];
        app.transcript.pending_permission = Some(
            serde_json::from_value(serde_json::json!({
                "request_id": "r1",
                "title": "Run a command",
                "detail": "cargo test\ncargo build",
                "options": [{"id": "o1", "label": "Allow", "kind": "allow_once"}],
            }))
            .expect("a request"),
        );
        let out = rendered(&mut app, 80, 30);
        let rows: Vec<&str> = out
            .lines()
            .map(|row| row.trim_matches(|c: char| c == '\u{2502}' || c.is_whitespace()))
            .collect();
        for expected in ["look first", "then act", "cargo test", "cargo build"] {
            assert!(
                rows.contains(&expected),
                "{expected:?} on its own row:\n{out}"
            );
        }
    }

    #[test]
    fn a_transcript_past_the_u16_row_limit_scrolls_to_its_end_and_back() {
        let mut app = headless();
        let body: String = (0..70_000).map(|row| format!("row {row}\n")).collect();
        app.transcript.messages = vec![
            message_with_id("m0", vec![Segment::Text("TOPMARKER".into())]),
            message_with_id("m1", vec![Segment::Reasoning(body)]),
            message_with_id("m2", vec![Segment::Text("ENDMARKER".into())]),
        ];
        let end = rendered(&mut app, 80, 24);
        assert!(
            end.contains("ENDMARKER"),
            "the newest row is in view:\n{end}"
        );
        assert!(
            app.transcript_bottom > u16::MAX as usize,
            "{}",
            app.transcript_bottom
        );

        app.transcript_scroll = Some(0);
        let top = rendered(&mut app, 80, 24);
        assert!(top.contains("TOPMARKER"), "row zero is reachable:\n{top}");

        app.transcript_scroll = Some(66_000);
        let middle = rendered(&mut app, 80, 24);
        assert!(
            middle.contains("row 65998"),
            "a row past 65,535 is drawn where it belongs:\n{middle}"
        );
    }

    #[test]
    fn a_changed_tool_call_rebuilds_its_card() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![completed_call("t1", "Darwin arm64")])];
        let _ = rendered(&mut app, 80, 24);

        app.tool_cards
            .borrow_mut()
            .get_mut(&card_key("t1"))
            .expect("cached after the first frame")
            .lines = vec![Line::from("STALEMARKER")];
        match &mut app.transcript.messages[0].segments[0] {
            Segment::ToolCall(call) => {
                call.result = Some("FreeBSD amd64".to_string());
                call.revision += 1;
            }
            _ => panic!("the first segment is the tool call"),
        }

        let out = rendered(&mut app, 80, 24);
        let new_revision = match &app.transcript.messages[0].segments[0] {
            Segment::ToolCall(call) => call.revision,
            _ => panic!("the first segment is the tool call"),
        };
        assert_eq!(
            app.tool_cards
                .borrow()
                .get(&card_key("t1"))
                .map(|card| card.revision),
            Some(new_revision),
            "a changed call re-stores the card, keyed on the new revision"
        );
        assert!(
            !out.contains("STALEMARKER"),
            "a changed call invalidates the cache, so it never leaves stale UI:\n{out}"
        );
    }

    #[test]
    fn a_vanished_tool_call_is_dropped_from_the_cache() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![
            completed_call("keep", "one"),
            completed_call("drop", "two"),
        ])];
        let _ = rendered(&mut app, 80, 24);
        assert_eq!(app.tool_cards.borrow().len(), 2, "both cards cached");

        app.transcript.messages = vec![message(vec![completed_call("keep", "one")])];
        let _ = rendered(&mut app, 80, 24);
        let cards = app.tool_cards.borrow();
        assert_eq!(
            cards.len(),
            1,
            "a call that left the transcript leaves the cache"
        );
        assert!(cards.contains_key(&card_key("keep")));
    }

    fn message_with_id(id: &str, segments: Vec<Segment>) -> TranscriptMessage {
        let json = serde_json::json!({
            "id": id,
            "role": "assistant",
            "segments": segments,
            "stop_reason": null,
            "usage": null,
            "error": null,
        });
        serde_json::from_value(json).expect("a message")
    }

    #[test]
    fn two_calls_sharing_an_id_across_messages_keep_their_own_cards() {
        let mut app = headless();
        app.transcript.messages = vec![
            message_with_id("m1", vec![completed_call("dup", "FIRSTOUT")]),
            message_with_id("m2", vec![completed_call("dup", "SECONDOUT")]),
        ];
        let out = rendered(&mut app, 100, 40);
        assert_eq!(
            app.tool_cards.borrow().len(),
            2,
            "one card per (message, call), not one shared by id"
        );
        assert!(
            out.contains("FIRSTOUT"),
            "the first call keeps its output:\n{out}"
        );
        assert!(
            out.contains("SECONDOUT"),
            "a second call with the same id is its own card, not the first one's lines:\n{out}"
        );
    }

    #[test]
    fn switching_conversations_drops_the_previous_cards() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![completed_call("keep", "one")])];
        let _ = rendered(&mut app, 80, 24);
        assert_eq!(app.tool_cards.borrow().len(), 1, "the card is cached");

        app.load_selected();
        assert!(
            app.tool_cards.borrow().is_empty(),
            "a conversation switch drops the old cards, so a call sharing an id in the \
             next conversation never renders the previous one's content"
        );
    }

    #[test]
    fn focusing_a_card_invalidates_its_unfocused_cache() {
        let mut app = headless();
        app.transcript.messages = vec![message(vec![completed_call("t1", "Darwin arm64")])];
        let _ = rendered(&mut app, 80, 24);

        app.tool_cards
            .borrow_mut()
            .get_mut(&card_key("t1"))
            .expect("cached unfocused after the first frame")
            .lines = vec![Line::from("STALEMARKER")];
        app.tool_focus = Some(whelk_core::event::ToolCallId("t1".into()));

        let out = rendered(&mut app, 80, 24);
        assert!(
            !out.contains("STALEMARKER"),
            "focusing a card rebuilds it rather than reusing the unfocused lines:\n{out}"
        );
        assert!(
            out.contains('\u{258c}'),
            "the rebuilt card carries the focused lead marker:\n{out}"
        );
    }

    #[test]
    fn the_diff_colors_cycle_are_saved_and_keep_the_markers() {
        use whelk_core::diff_palette::DiffPalette;
        let mut app = headless();
        app.ledger = theme::DARK;
        app.next_diff_palette();
        assert_eq!(app.ledger.diff, DiffPalette::Colorblind);
        assert_eq!(app.stored_diff_palette(), DiffPalette::Colorblind);

        let lines = diff_lines("@@ -1 +1 @@\n-old\n+new", &app.ledger, usize::MAX);
        let shown: Vec<(String, Option<ratatui::style::Color>)> = lines
            .iter()
            .map(|line| (line.to_string().trim().to_string(), line.style.fg))
            .collect();
        assert_eq!(
            shown[1],
            (
                "-old".to_string(),
                Some(theme::DARK.diff_removed_colorblind)
            )
        );
        assert_eq!(
            shown[2],
            ("+new".to_string(), Some(theme::DARK.diff_added_colorblind))
        );

        app.next_diff_palette();
        app.next_diff_palette();
        assert_eq!(app.ledger.diff, DiffPalette::Default);
    }

    #[test]
    fn an_appearance_change_invalidates_the_card() {
        let mut app = headless();
        app.ledger = theme::LIGHT;
        app.transcript.messages = vec![message(vec![completed_call("t1", "Darwin arm64")])];
        let _ = rendered(&mut app, 80, 24);

        app.tool_cards
            .borrow_mut()
            .get_mut(&card_key("t1"))
            .expect("cached under the light appearance")
            .lines = vec![Line::from("STALEMARKER")];
        app.ledger = theme::DARK;

        let out = rendered(&mut app, 80, 24);
        assert!(
            !out.contains("STALEMARKER"),
            "a theme change rebuilds the card rather than reusing the old colors:\n{out}"
        );
        assert!(
            out.contains("Darwin arm64"),
            "the rebuilt card still shows its output:\n{out}"
        );
    }

    #[test]
    fn a_list_scrolls_to_keep_the_selection_in_view() {
        assert_eq!(
            list_scroll_offset(2, 1, 0, 24),
            0,
            "a selection on the first screen does not scroll"
        );
        assert_eq!(
            list_scroll_offset(2, 1, 30, 24),
            11,
            "a selection past the visible rows scrolls so its bottom stays in view"
        );
    }

    #[test]
    fn a_badged_connector_call_shows_its_badge() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t5".into()),
            name: "fetch".to_string(),
            arguments: r#"{"url":"https://example.com"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: None,
            parts: Vec::new(),
            model_view: None,
            source: Some(whelk_core::event::ToolSource {
                connector_id: "searxng".to_string(),
                badged: true,
                tier: None,
            }),
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let header: String = tool_call_lines(&call, &theme::LIGHT, false)[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            header.contains("searxng"),
            "a badged connector call names the connector in the transcript: {header}"
        );
    }

    #[test]
    fn a_read_file_output_is_highlighted_by_its_language() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t3".into()),
            name: "read_file".to_string(),
            arguments: r#"{"path":"src/main.rs"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: Some("let count = 42;".to_string()),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let lines = tool_call_lines(&call, &theme::LIGHT, false);
        // A highlighted row is one span per token; a plain row is one span.
        // The number standing alone proves the language ran, in whatever
        // ink the ledger gives a number.
        let tokenized = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .any(|span| span.content.as_ref() == "42");
        assert!(
            tokenized,
            "the number 42 is its own token, proving the language ran"
        );
        let colors = line_colors(&lines);
        assert!(
            !colors.contains(&theme::LIGHT.failure),
            "a number in a code block does not wear the failure red"
        );
    }

    #[test]
    fn an_edit_diff_part_uses_the_add_and_delete_colors() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t4".into()),
            name: "edit_file".to_string(),
            arguments: r#"{"path":"src/main.rs"}"#.to_string(),
            status: Some(ToolCallStatus::Completed),
            result: None,
            parts: vec![whelk_core::event::ToolResultPart::Diff {
                path: "src/main.rs".to_string(),
                diff: "@@ -1 +1 @@\n-old\n+new".to_string(),
            }],
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        };
        let lines = tool_call_lines(&call, &theme::LIGHT, true);
        let colors = line_colors(&lines);
        assert!(
            colors.contains(&theme::LIGHT.success) && colors.contains(&theme::LIGHT.failure),
            "a diff part colors additions success and deletions failure"
        );
    }

    #[test]
    fn a_running_command_shows_the_tail_of_its_live_output() {
        let call = ToolCallView {
            id: whelk_core::event::ToolCallId("t5".into()),
            name: "bash".to_string(),
            arguments: r#"{"command":"scripts/precheck.sh"}"#.to_string(),
            status: None,
            result: None,
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: (1..=30).map(|i| format!("step {i}\n")).collect(),
            children: Vec::new(),
            revision: 0,
        };
        let text: Vec<String> = tool_call_lines(&call, &theme::LIGHT, false)
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(text.iter().any(|row| row.trim() == "step 30"), "{text:?}");
        assert!(!text.iter().any(|row| row.trim() == "step 1"), "{text:?}");
    }

    #[test]
    fn ctrl_y_on_a_conversation_that_is_not_armed_says_so() {
        let mut app = headless();
        app.key(KeyCode::Char('y'), KeyModifiers::CONTROL);
        assert!(!matches!(app.overlay, Some(Overlay::Changes(_))));
        assert!(app.notice.as_ref().is_some_and(|(_, failed)| *failed));
    }

    fn hub_server_ws(workspace: Option<&str>) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: "hub1".to_string(),
            name: "Your server".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: false,
            workspace: workspace.map(str::to_string),
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        }
    }

    #[test]
    fn auto_arm_on_a_workspace_less_server_arms_the_conversation() {
        let mut app = headless();
        app.record
            .store
            .upsert_server(&hub_server_ws(None))
            .expect("writes");
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: "c1".to_string(),
                title: "Work".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        app.auto_arm("c1");
        assert!(
            !app.arming.is_empty(),
            "a capable server arms the thread even with no workspace (ADR-0165)"
        );
    }

    #[test]
    fn start_conversation_opens_a_chat_without_waiting_on_the_server() {
        let mut app = headless();
        app.record
            .store
            .upsert_server(&hub_server_ws(None))
            .expect("writes");
        let before = app.conversations.len();
        app.start_conversation();
        assert_eq!(
            app.conversations.len(),
            before + 1,
            "New Chat creates the chat at once; it never waits on the arm"
        );
        assert!(
            app.current().is_some(),
            "the new chat is open and selected the moment New Chat is pressed"
        );
        assert!(
            !app.arming.is_empty(),
            "the agent arms on a background thread, so opening never blocks on the server"
        );
    }

    #[test]
    fn a_second_arm_of_the_same_conversation_is_ignored_while_one_is_in_flight() {
        let mut app = headless();
        let (_sender, receiver) = std::sync::mpsc::channel();
        app.arming.insert(
            "c1".to_string(),
            ArmingInFlight {
                plan: crate::arm::ArmPlan {
                    conversation_id: "c1".to_string(),
                    base_url: "http://hub.local".to_string(),
                    kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
                    token: None,
                    member: None,
                    workspace: "~/work".to_string(),
                    model: "qwen".to_string(),
                    system_prompt: None,
                    preset_connector_ids: Vec::new(),
                    mcp_servers: Vec::new(),
                    skills: Vec::new(),
                    memory: false,
                    policy: None,
                    git: None,
                },
                since: whelk_server_client::session::FRESH,
                receiver,
            },
        );
        app.begin_arm("c1", whelk_server_client::session::FRESH)
            .expect("the guard returns Ok");
        assert_eq!(
            app.arming.len(),
            1,
            "a second arm of the same conversation must not start a second mint"
        );
    }

    fn partner_form() -> PartnerForm {
        PartnerForm {
            server: hub_server(),
            partner: String::new(),
            rate: "0".to_string(),
            expires_hours: "24".to_string(),
            renewable: false,
            field: PartnerField::Partner,
            models: vec![
                whelk_server_client::ServedModel {
                    id: "local/a".to_string(),
                    cloud: false,
                },
                whelk_server_client::ServedModel {
                    id: "anthropic/claude".to_string(),
                    cloud: true,
                },
            ],
            picked: std::collections::HashSet::new(),
            cursor: 0,
            problem: None,
            loading: None,
            minting: None,
            grant: None,
            grants: vec![whelk_server_client::RenewableGrant {
                id: "c1".to_string(),
                partner: "Klik".to_string(),
                allowed_models: vec!["local/a".to_string()],
                expires_at: 9,
            }],
            grant_cursor: 0,
            confirm_revoke: None,
            grants_loading: None,
            revoking: None,
        }
    }

    #[test]
    fn a_partner_scope_needs_a_name_a_model_and_valid_numbers() {
        let mut form = partner_form();
        assert!(form.scope().is_err(), "no partner name is refused");
        form.partner = "Klik".to_string();
        assert!(form.scope().is_err(), "no picked model is refused");
        form.picked.insert(1);
        let (models, rate, expires) = form.scope().expect("a named partner with a model mints");
        assert_eq!(models, vec!["anthropic/claude".to_string()]);
        assert_eq!(rate, 0);
        assert_eq!(expires, 24 * 3600, "expiry is hours turned into seconds");
        form.rate = "notanumber".to_string();
        assert!(form.scope().is_err(), "a non-number rate is refused");
        form.rate = "60".to_string();
        form.expires_hours = "0".to_string();
        assert!(form.scope().is_err(), "a zero expiry is refused");
        form.expires_hours = "721".to_string();
        assert!(form.scope().is_err(), "an expiry past 30 days is refused");
        form.expires_hours = "720".to_string();
        assert!(
            form.scope().is_ok(),
            "an expiry at the 30-day ceiling mints"
        );
    }

    #[test]
    fn the_field_cycle_reaches_the_model_list_and_wraps() {
        let mut form = partner_form();
        assert_eq!(form.field, PartnerField::Partner);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Rate);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Expires);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Renewable);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Models);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Grants);
        form.next_field(true);
        assert_eq!(form.field, PartnerField::Partner, "the cycle wraps");
    }

    #[test]
    fn a_grant_is_renewable_only_when_the_person_turns_it_on() {
        let mut app = headless();
        app.overlay = Some(Overlay::Partner(Box::new(partner_form())));
        for _ in 0..3 {
            app.partner_key(KeyCode::Tab);
        }
        assert!(
            !app.partner_mut().unwrap().renewable,
            "a new grant is not renewable"
        );
        app.partner_key(KeyCode::Char(' '));
        assert!(app.partner_mut().unwrap().renewable);
        assert!(grant_notes(false)[0].contains("cannot be recalled"));
        assert!(grant_notes(true)[0].contains("until you revoke it"));
    }

    #[test]
    fn a_revoke_waits_for_the_person_to_confirm() {
        let mut app = headless();
        app.overlay = Some(Overlay::Partner(Box::new(PartnerForm {
            field: PartnerField::Grants,
            ..partner_form()
        })));
        app.partner_key(KeyCode::Delete);
        assert_eq!(app.partner_mut().unwrap().confirm_revoke, Some(0));
        app.partner_key(KeyCode::Char('n'));
        let form = app.partner_mut().unwrap();
        assert_eq!(form.confirm_revoke, None);
        assert!(form.revoking.is_none(), "any key but y keeps the grant");
        app.partner_key(KeyCode::Delete);
        app.partner_key(KeyCode::Char('y'));
        let form = app.partner_mut().unwrap();
        assert_eq!(form.confirm_revoke, None);
        assert!(form.revoking.is_some(), "y sends the revoke");
    }

    #[test]
    fn a_qr_renders_as_block_characters() {
        let lines = qr_lines("whelk-partner-grant-token");
        assert!(!lines.is_empty(), "a non-empty string renders a QR");
        assert!(
            lines.iter().any(|line| {
                line.contains('\u{2588}') || line.contains('\u{2580}') || line.contains('\u{2584}')
            }),
            "the QR uses block characters for dark modules"
        );
    }

    fn line_colors(lines: &[Line<'static>]) -> std::collections::HashSet<ratatui::style::Color> {
        lines
            .iter()
            .flat_map(|line| {
                std::iter::once(line.style.fg).chain(line.spans.iter().map(|span| span.style.fg))
            })
            .flatten()
            .collect()
    }

    fn connector(id: &str, enabled: bool) -> whelk_server_client::Connector {
        whelk_server_client::Connector {
            id: id.to_string(),
            display_name: id.to_string(),
            badged: false,
            egress: whelk_core::connector_egress::ConnectorEgress::Unknown,
            enabled,
            auth: "not_required".to_string(),
            cost_micros: None,
            access: None,
        }
    }

    fn preset(id: &str, name: &str) -> whelk_record::store::Preset {
        whelk_record::store::Preset {
            id: id.to_string(),
            name: name.to_string(),
            system_prompt: String::new(),
            server_id: None,
            model_id: None,
            connector_ids: Vec::new(),
            author: None,
            created_at: 1,
            origin: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
            exported_at: None,
        }
    }

    fn server_row(id: &str) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: id.to_string(),
            name: "Studio".to_string(),
            base_url: "http://127.0.0.1:1234".to_string(),
            kind: "openai_compat".to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 0,
        }
    }

    fn answered_by_cloud(app: &mut App) {
        app.conversations.push(whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "a question".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        });
        app.cloud_answered.insert("c1".to_string());
    }

    fn cloud_key_row() -> whelk_record::store::Server {
        whelk_record::store::Server {
            kind: whelk_record::store::KIND_ANTHROPIC.to_string(),
            ..server_row("cloud")
        }
    }

    #[test]
    fn a_cloud_answer_with_only_a_cloud_key_offers_the_move() {
        let mut app = headless();
        app.record
            .store
            .upsert_server(&cloud_key_row())
            .expect("saved");
        answered_by_cloud(&mut app);
        assert!(app.move_offer_shows());
        let screen = rendered(&mut app, 120, 14);
        assert!(
            screen.contains("Move to a model you run"),
            "the offer is drawn:\n{screen}"
        );
    }

    #[test]
    fn dismissing_the_offer_hides_it_for_the_session() {
        let mut app = headless();
        answered_by_cloud(&mut app);
        assert!(app.move_offer_shows());
        app.key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.move_offer_shows());
        let screen = rendered(&mut app, 120, 14);
        assert!(!screen.contains("Move to a model you run"), "{screen}");
    }

    #[test]
    fn a_configured_server_or_a_local_turn_shows_no_offer() {
        let mut app = headless();
        answered_by_cloud(&mut app);
        app.record
            .store
            .upsert_server(&server_row("studio"))
            .expect("saved");
        assert!(!app.move_offer_shows());
        let mut local = headless();
        answered_by_cloud(&mut local);
        local.note_cloud_turn("c1", false);
        assert!(!local.move_offer_shows());
    }

    #[test]
    fn accepting_the_offer_opens_the_add_form_with_a_scan_and_clears_the_offer() {
        let mut app = headless();
        app.record
            .store
            .upsert_server(&cloud_key_row())
            .expect("saved");
        answered_by_cloud(&mut app);
        app.key(KeyCode::Char('n'), KeyModifiers::CONTROL);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the offer must open the add-server flow");
        };
        assert!(form.discovery.is_some(), "the form scans the network");
        assert!(!form.first_run);
        assert!(!app.move_offer_shows());
    }

    #[test]
    fn the_cloud_kind_the_offer_ignores_is_the_one_the_record_stores() {
        assert!(!whelk_server_client::move_offer::has_local_server([
            whelk_record::store::KIND_ANTHROPIC
        ]));
    }

    #[test]
    fn a_first_run_goes_straight_to_the_answer_and_does_not_ask_approval() {
        let mut app = headless();
        app.offer_first_server();
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("a first run must lead with the answer, not an approval prompt");
        };
        assert!(form.first_run);
        assert!(
            app.stored(crate::approvals::APPROVAL_POLICY_KEY).is_none(),
            "the first run asks nothing about approvals"
        );
        assert_eq!(
            whelk_server_client::APPROVAL_RUNGS[crate::approvals::starting_rung(None)],
            "writes",
            "the recommended default applies without a prompt"
        );
    }

    #[test]
    fn the_cloud_key_answer_is_offered_with_its_custody_line() {
        let mut app = headless();
        app.offer_first_server();
        let screen = rendered(&mut app, 100, 40);
        assert!(screen.contains("CLOUD KEY"), "{screen}");
        assert!(
            screen.contains("sends your prompts to Anthropic"),
            "{screen}"
        );
        assert!(
            screen.contains("No Whelk service is in the path"),
            "{screen}"
        );

        let Some(form) = app.add_server_mut() else {
            panic!("the first-run form is open");
        };
        assert_eq!(
            form.field_count(),
            5,
            "address, name, api key, cloud key, then the paste-a-code field"
        );
        app.add_server_key(KeyCode::Tab);
        app.add_server_key(KeyCode::Tab);
        app.add_server_key(KeyCode::Tab);
        for typed in "sk-ant-test".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert_eq!(form.cloud_key, "sk-ant-test");
        assert!(form.address.is_empty(), "the address field is untouched");
    }

    #[test]
    fn the_arm_form_starts_at_the_saved_approvals_choice() {
        for (saved, rung) in [
            ("everyAction", "every_action"),
            ("readOnlyAutomatic", "leaves_workspace"),
            ("aFutureChoice", "writes"),
        ] {
            let mut app = headless();
            app.record
                .store
                .upsert_server(&hub_server_ws(Some("/srv/work")))
                .expect("row");
            app.record
                .store
                .set_setting(crate::approvals::APPROVAL_POLICY_KEY, saved)
                .expect("saved");
            open_conversation(&mut app, "c1");
            app.open_arm_form("c1");
            let Some(Overlay::Arm(form)) = &app.overlay else {
                panic!("the arm form did not open");
            };
            assert_eq!(
                form.rung
                    .map(|index| whelk_server_client::APPROVAL_RUNGS[index]),
                Some(rung),
                "{saved}"
            );
        }
    }

    #[test]
    fn a_device_with_no_server_is_offered_one() {
        let mut app = headless();
        app.record
            .store
            .set_setting(
                crate::approvals::APPROVAL_POLICY_KEY,
                &crate::approvals::stored(crate::approvals::Approvals::ChangesAndCommands),
            )
            .expect("saved");
        app.offer_first_server();
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("a first run must offer a server");
        };
        assert!(form.first_run);
    }

    #[test]
    fn first_run_leads_with_the_whelk_server_and_the_other_ways_are_below() {
        let intro = add_server_intro(true);
        let server = intro
            .find("Whelk Server")
            .expect("first run leads with a Whelk Server");
        let other = intro
            .find("Other ways to answer")
            .expect("first run groups the fallbacks under Other ways to answer");
        let runtime = intro
            .find("localhost:1234")
            .expect("first run still names a direct local runtime");
        assert!(
            server < other && other < runtime,
            "the Whelk Server leads and the other ways are below it: {intro}"
        );
        assert!(
            intro.contains("recommended path") && intro.contains("No server is required"),
            "the Whelk Server is the recommended path, and the run still works with no server: {intro}"
        );
    }

    #[test]
    fn a_device_that_already_has_a_server_is_left_alone() {
        let mut app = headless();
        app.record
            .store
            .upsert_server(&server_row("srv-1"))
            .expect("stored");
        app.offer_first_server();
        assert!(
            app.overlay.is_none(),
            "a configured device must not be interrupted"
        );
    }

    #[test]
    fn typing_fills_the_focused_field_and_tab_moves_on() {
        let mut app = headless();
        app.toggle_servers();
        for typed in "box:1234".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        app.add_server_key(KeyCode::Tab);
        for typed in "Studio".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form is open");
        };
        assert_eq!(form.address, "box:1234");
        assert_eq!(form.name, "Studio");
        assert!(form.api_key.is_empty());
    }

    #[test]
    fn an_empty_address_is_refused_without_reaching_the_network() {
        let mut app = headless();
        app.toggle_servers();
        app.add_server_key(KeyCode::Enter);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert!(
            form.problem
                .as_deref()
                .is_some_and(|it| it.contains("address")),
            "got {:?}",
            form.problem
        );
        assert!(
            app.record.store.servers().expect("read").is_empty(),
            "nothing may be written"
        );
    }

    #[test]
    fn enter_hands_the_test_to_a_thread_rather_than_freezing_the_screen() {
        let mut app = headless();
        app.toggle_servers();
        for typed in "127.0.0.1:1".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        app.add_server_key(KeyCode::Enter);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert!(form.probe.is_some(), "Enter must start a probe");
        assert!(
            app.record.store.servers().expect("read").is_empty(),
            "nothing is written until the probe answers"
        );
        let screen = rendered(&mut app, 80, 24);
        assert!(
            screen.contains("Testing"),
            "the form must say so:\n{screen}"
        );
    }

    #[test]
    fn a_found_server_fills_the_address_with_no_typing() {
        let mut app = headless();
        let (sender, receiver) = std::sync::mpsc::channel();
        sender
            .send(vec![Discovered {
                name: "Whelk Server (192.168.1.5:41235)".to_string(),
                base_url: "http://192.168.1.5:41235".to_string(),
            }])
            .expect("send");
        app.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            first_run: true,
            discovery: Some(receiver),
            ..AddServer::default()
        })));
        assert!(app.drain_discovery(), "a found server is drained");
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert_eq!(form.address, "http://192.168.1.5:41235");
        assert_eq!(form.discovered.len(), 1);
    }

    #[test]
    fn keys_are_ignored_while_a_probe_is_in_flight() {
        let mut app = headless();
        app.toggle_servers();
        for typed in "127.0.0.1:1".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        app.add_server_key(KeyCode::Enter);
        app.add_server_key(KeyCode::Char('z'));
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert_eq!(
            form.address, "127.0.0.1:1",
            "a field in flight must not be edited"
        );
    }

    fn pair_link(url: &str, name: &str, kind: &str) -> String {
        whelk_core::pairing::encode_pairing_code(
            vec![whelk_core::pairing::RosterEntry {
                name: Some(name.to_string()),
                urls: vec![url.to_string()],
                token: None,
                kind: Some(kind.to_string()),
                workspace: None,
                device_key: None,
            }],
            None,
            None,
            Vec::new(),
            None,
        )
        .url
        .expect("a roster code")
    }

    #[test]
    fn a_pasted_pair_code_starts_a_reachability_probe_rather_than_writing_at_once() {
        let mut app = headless();
        app.toggle_servers();
        let code = pair_link(
            "http://hub.local:41235",
            "Hub",
            whelk_record::store::KIND_WHELK_HUB,
        );
        let Some(form) = app.add_server_mut() else {
            panic!("the add form is open");
        };
        form.code = code;
        app.add_server_key(KeyCode::Enter);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open while the probe runs");
        };
        assert!(form.pairing.is_some(), "Enter on a code starts a probe");
        assert!(form.problem.is_none());
        assert!(
            app.record.store.servers().expect("read").is_empty(),
            "nothing is written until the probe answers"
        );
    }

    #[test]
    fn a_whelk_pair_code_applied_through_the_overlay_writes_the_reachable_server() {
        let mut app = headless();
        let url = whelk_core::pairing::decode_pairing_code(pair_link(
            "http://hub.local:41235",
            "Hub",
            whelk_record::store::KIND_WHELK_HUB,
        ))
        .code
        .expect("the roster code decodes");
        let (sender, receiver) = std::sync::mpsc::channel();
        sender
            .send(
                std::iter::once("http://hub.local:41235".to_string())
                    .collect::<std::collections::HashSet<_>>(),
            )
            .expect("send the reachable set");
        app.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            pairing: Some((url, receiver)),
            ..AddServer::default()
        })));
        assert!(app.drain_pairing(), "the probe result is drained");
        let servers = app.record.store.servers().expect("servers");
        assert_eq!(servers.len(), 1, "the paired server landed on the roster");
        assert_eq!(servers[0].base_url, "http://hub.local:41235");
        assert_eq!(servers[0].kind, whelk_record::store::KIND_WHELK_HUB);
        assert!(
            matches!(&app.notice, Some((line, false)) if line.contains("Added the server")),
            "the outcome is said: {:?}",
            app.notice
        );
    }

    #[test]
    fn an_unreachable_pair_code_says_so_and_writes_nothing() {
        let mut app = headless();
        let url = whelk_core::pairing::decode_pairing_code(pair_link(
            "http://hub.local:41235",
            "Hub",
            whelk_record::store::KIND_WHELK_HUB,
        ))
        .code
        .expect("decodes");
        let (sender, receiver) = std::sync::mpsc::channel();
        sender
            .send(std::collections::HashSet::new())
            .expect("send an empty reachable set");
        app.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            pairing: Some((url, receiver)),
            ..AddServer::default()
        })));
        assert!(app.drain_pairing());
        assert!(
            app.record.store.servers().expect("servers").is_empty(),
            "an address that did not answer writes no row"
        );
        assert!(
            matches!(&app.notice, Some((line, true)) if line.contains("did not answer")),
            "the host is named: {:?}",
            app.notice
        );
    }

    #[test]
    fn a_seat_invite_pasted_into_the_add_flow_opens_the_seat_join() {
        let mut app = headless();
        app.toggle_servers();
        let invite =
            whelk_core::seat_invite::encode_seat_invite(whelk_core::seat_invite::SeatInvite {
                url: "https://mac-mini.local:41235".to_string(),
                code: "invite-xyz".to_string(),
                label: Some("Acme".to_string()),
            });
        let Some(form) = app.add_server_mut() else {
            panic!("the add form is open");
        };
        form.code = invite.clone();
        app.add_server_key(KeyCode::Enter);
        let Some(Overlay::Seat(panel)) = &app.overlay else {
            panic!("a seat invite routes to the seat join");
        };
        let join = panel.join.as_ref().expect("a prefilled join form");
        assert_eq!(join.invite, invite, "the invite rides into the join form");
    }

    #[test]
    fn a_bad_pasted_code_is_refused_with_the_shared_sentence() {
        let mut app = headless();
        app.toggle_servers();
        let Some(form) = app.add_server_mut() else {
            panic!("the add form is open");
        };
        form.code = "whelk://pair?blob=not-a-real-code".to_string();
        app.add_server_key(KeyCode::Enter);
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open");
        };
        assert!(
            form.problem
                .as_deref()
                .is_some_and(|problem| problem.contains("pairing code")),
            "got {:?}",
            form.problem
        );
    }

    #[test]
    fn an_unpaired_invite_pairs_a_server_that_renew_can_resolve() {
        let mut app = headless();
        let invite = whelk_core::seat_invite::SeatInvite {
            url: "https://mac-mini.local:41235".to_string(),
            code: "invite-xyz".to_string(),
            label: Some("Acme".to_string()),
        };
        let link = whelk_core::seat_invite::encode_seat_invite(invite.clone());
        assert!(app.record.store.servers().expect("servers").is_empty());

        let (base_url, _token, code, server_id) = app
            .resolve_join_target(&link, 0, &[])
            .expect("an unpaired invite pairs its server");
        assert_eq!(base_url, invite.url);
        assert_eq!(code, invite.code);
        assert!(!server_id.is_empty());

        app.record
            .store
            .set_setting(crate::seat::SEAT_SERVER_KEY, &server_id)
            .expect("record the seat server");
        let named = app
            .stored(crate::seat::SEAT_SERVER_KEY)
            .expect("the seat server id is stored");
        let resolved = app
            .record
            .store
            .servers()
            .expect("servers")
            .into_iter()
            .find(|server| server.id == named)
            .expect("renew_seat_on_start can resolve the invite server");
        assert_eq!(resolved.base_url, invite.url);
        assert_eq!(resolved.name, "Acme");
        assert_eq!(resolved.kind, whelk_record::store::KIND_WHELK_HUB);
    }

    #[test]
    fn the_seat_panel_makes_an_invite_and_shows_its_code_and_link_free_of_charge() {
        let hub = whelk_server_client::fake::FakeHub::start(|seen| match seen.route() {
            "/roster/invite" => whelk_server_client::fake::Answer::ok(
                serde_json::json!({ "code": "invite-xyz", "sub": null }),
            ),
            _ => whelk_server_client::fake::Answer::ok(serde_json::json!({})),
        });
        let mut app = headless();
        let mut server = hub_server_ws(None);
        server.base_url = hub.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        app.toggle_seat();
        let idle = rendered(&mut app, 100, 40);
        assert!(idle.contains("A seat is free"), "{idle}");
        assert!(!idle.contains("Enterprise"), "{idle}");

        app.seat_key(KeyCode::Char('i'));
        assert!(
            pump(
                &mut app,
                |app| matches!(&app.overlay, Some(Overlay::Seat(panel)) if panel.invite.is_some()),
                10
            ),
            "the server's invite arrives"
        );
        let shown = rendered(&mut app, 100, 80);
        assert!(shown.contains("Invite code  invite-xyz"), "{shown}");
        assert!(shown.contains("whelk://seat?blob="), "{shown}");
        assert!(!shown.contains("Enterprise"), "{shown}");
    }

    #[test]
    fn joining_with_an_invite_stores_the_lease_the_server_gave() {
        let hub = whelk_server_client::fake::FakeHub::start(|seen| match seen.route() {
            "/seat/accept" => {
                whelk_server_client::fake::Answer::ok(serde_json::json!({ "lease": "lease-token" }))
            }
            "/license" => whelk_server_client::fake::Answer::ok(serde_json::json!({
                "license": "license-token",
                "org": "Home",
                "seats": 3,
                "assigned": 1,
                "exp": 4_000_000_000_i64,
            })),
            _ => whelk_server_client::fake::Answer::ok(serde_json::json!({})),
        });
        let mut app = headless();
        let mut server = hub_server_ws(None);
        server.base_url = hub.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        app.toggle_seat();
        app.seat_key(KeyCode::Char('j'));
        for typed in "invite-xyz".chars() {
            app.seat_key(KeyCode::Char(typed));
        }
        app.seat_key(KeyCode::Tab);
        for typed in "sam".chars() {
            app.seat_key(KeyCode::Char(typed));
        }
        app.seat_key(KeyCode::Enter);
        assert!(
            pump(
                &mut app,
                |app| app.stored(crate::seat::SEAT_LEASE_KEY).is_some(),
                10
            ),
            "the join stores the lease"
        );
        assert_eq!(
            app.stored(crate::seat::SEAT_LEASE_KEY).as_deref(),
            Some("lease-token")
        );
        let sent = hub.seen();
        let accept = sent
            .iter()
            .find(|seen| seen.route() == "/seat/accept")
            .expect("the code is sent to the server");
        assert_eq!(accept.json()["code"], "invite-xyz");
        assert_eq!(accept.json()["sub"], "sam");
    }

    #[test]
    fn an_invite_for_a_paired_server_reuses_it_and_pairs_no_second_one() {
        let mut app = headless();
        let existing = (
            "srv-existing".to_string(),
            "Acme".to_string(),
            "https://mac-mini.local:41235".to_string(),
        );
        let invite = whelk_core::seat_invite::SeatInvite {
            url: "https://mac-mini.local:41235/".to_string(),
            code: "invite-xyz".to_string(),
            label: Some("Acme".to_string()),
        };
        let link = whelk_core::seat_invite::encode_seat_invite(invite);
        let (_base_url, _token, _code, server_id) = app
            .resolve_join_target(&link, 0, std::slice::from_ref(&existing))
            .expect("a paired invite resolves");
        assert_eq!(server_id, existing.0);
        assert!(app.record.store.servers().expect("servers").is_empty());
    }

    #[test]
    fn a_refused_address_reports_and_writes_nothing() {
        let mut app = headless();
        app.toggle_servers();
        for typed in "127.0.0.1:1".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        app.add_server_key(KeyCode::Enter);
        for _ in 0..600 {
            app.drain_probe();
            let done = matches!(&app.overlay, Some(Overlay::AddServer(f)) if f.probe.is_none());
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let Some(Overlay::AddServer(form)) = &app.overlay else {
            panic!("the form stays open on a refusal");
        };
        assert!(form.probe.is_none(), "the probe must finish");
        assert!(form.problem.is_some(), "it must say what went wrong");
        assert!(
            app.record.store.servers().expect("read").is_empty(),
            "a server that could not be reached is not written"
        );
    }

    #[test]
    fn the_form_normalizes_through_the_shared_helper() {
        let bare = AddServer {
            address: "127.0.0.1:1234".to_string(),
            ..AddServer::default()
        };
        assert_eq!(bare.base_url().as_deref(), Some("http://127.0.0.1:1234"));

        let pasted = AddServer {
            address: "https://hub.example/openai/v1/".to_string(),
            ..AddServer::default()
        };
        assert_eq!(
            pasted.base_url().as_deref(),
            Some("https://hub.example/openai/v1"),
            "a pasted path must survive, because chat_base leaves it alone"
        );

        let wrong = AddServer {
            address: "ftp://box:21".to_string(),
            ..AddServer::default()
        };
        assert_eq!(
            wrong.base_url(),
            None,
            "a scheme Whelk cannot use is refused"
        );
    }

    #[test]
    fn the_identity_url_matches_the_linux_client() {
        assert_eq!(
            identity_url("http://127.0.0.1:8080", "props"),
            "http://127.0.0.1:8080/props",
            "a missing slash makes every identity probe fail, and llama.cpp is then stored as mlx_lm"
        );
        assert_eq!(
            identity_url("http://box:8080/", "/props"),
            "http://box:8080/props",
            "one slash, however each side spells it"
        );
        for dialect in whelk_core::discovery::LocalDialect::all() {
            let Some(path) = dialect.identity_path() else {
                continue;
            };
            let url = identity_url("http://box:8080", path);
            assert!(
                url.starts_with("http://box:8080/"),
                "{dialect:?} composed {url}"
            );
            assert!(
                !url.contains("8080//"),
                "{dialect:?} doubled the slash: {url}"
            );
        }
    }

    #[test]
    fn the_probe_and_the_turn_ask_the_same_server() {
        for typed in ["http://127.0.0.1:1234", "https://hub.example/openai/v1"] {
            let base = whelk_core::address::chat_base(typed);
            assert!(
                !base.contains("/v1/v1"),
                "a pasted /v1 must not be doubled: {base}"
            );
        }
        assert_eq!(
            whelk_core::address::chat_base("http://127.0.0.1:1234"),
            "http://127.0.0.1:1234/v1",
            "a bare address gains the prefix the turn will use"
        );
    }

    #[test]
    fn the_api_key_is_never_drawn() {
        let mut app = headless();
        app.toggle_servers();
        app.add_server_key(KeyCode::Tab);
        app.add_server_key(KeyCode::Tab);
        for typed in "sk-secret".chars() {
            app.add_server_key(KeyCode::Char(typed));
        }
        let screen = rendered(&mut app, 80, 24);
        assert!(
            !screen.contains("sk-secret"),
            "the key was drawn:\n{screen}"
        );
        assert!(
            screen.contains("ADDRESS"),
            "the form is on screen:\n{screen}"
        );
    }

    /// Drains every worker until `until` holds or `seconds` pass.
    fn pump(app: &mut App, until: impl Fn(&App) -> bool, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        loop {
            app.drain_workers();
            if until(app) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn open_conversation(app: &mut App, id: &str) {
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: id.to_string(),
                title: "Work".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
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
            .expect("listed");
        app.load_selected();
    }

    #[test]
    fn a_sealed_copy_opens_with_the_finished_messages_and_a_valid_seal() {
        let mut app = headless();
        app.record.store.adopt_device_key(Some(vec![5u8; 32]));
        open_conversation(&mut app, "c1");
        for (kind, line) in [
            (
                "message_start",
                r#"{"type":"message_start","message_id":"u1","role":"user"}"#,
            ),
            (
                "message_end",
                r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#,
            ),
            (
                "message_start",
                r#"{"type":"message_start","message_id":"a1","role":"assistant"}"#,
            ),
        ] {
            app.record
                .store
                .append("c1", kind, 1_700, line)
                .expect("append");
        }
        app.start_sealed_copy();
        let copy = app.current().expect("the copy is open").id.clone();
        assert_ne!(copy, "c1");
        assert_eq!(app.record.store.events(&copy).expect("events").len(), 3);
        assert_eq!(
            app.record.store.seal_signature_state(&copy).expect("state"),
            whelk_core::seal::SignatureState::Signed
        );
        assert_eq!(app.record.conversations().expect("list").len(), 2);
        let notice = broken_seal_notice("Seal broken: an entry is missing from this conversation.");
        assert!(notice.contains("does not show"));
        assert!(notice.contains("start a new sealed chat from here"));
    }

    #[test]
    fn a_streamed_reply_folds_in_patches_to_the_same_transcript_as_a_full_fold() {
        let mut app = headless();
        open_conversation(&mut app, "c1");
        let lines = [
            r#"{"type":"message_start","message_id":"u1","role":"user"}"#,
            r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#,
            r#"{"type":"message_start","message_id":"a1","role":"assistant"}"#,
            r#"{"type":"message_delta","message_id":"a1","channel":"text","text":"one "}"#,
            r#"{"type":"message_delta","message_id":"a1","channel":"text","text":"two"}"#,
            r#"{"type":"message_end","message_id":"a1","stop_reason":"natural"}"#,
        ];
        for (index, line) in lines.iter().enumerate() {
            app.arriving.push(whelk_record::store::StoredEvent {
                seq: index as i64,
                timestamp: 1_000 + index as i64,
                payload: line.to_string(),
            });
            app.refold("c1");
            assert_eq!(
                app.transcript,
                chat::fold(&app.arriving).expect("readable"),
                "after {} events",
                index + 1
            );
        }
        assert_eq!(app.transcript.messages[1].text(), "one two");
    }

    #[test]
    fn a_seat_paired_client_opens_a_new_chat_and_round_trips_a_reply() {
        let reply = [
            serde_json::json!({ "type": "message_start", "message_id": "a1", "role": "assistant" }),
            serde_json::json!({
                "type": "message_delta",
                "message_id": "a1",
                "channel": "text",
                "text": "Whelk keeps your chat on hardware you own."
            }),
            serde_json::json!({ "type": "message_end", "message_id": "a1", "stop_reason": "natural" }),
        ];
        let hub = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], reply.to_vec());
        let mut app = headless();

        // Pair to the Whelk Server by seat: a tokenless hub row and a stored
        // seat lease for it. The hub holds no API key, so only the lease can
        // credential a chat.
        let mut server = hub_server_ws(Some("/srv/work"));
        server.base_url = hub.base_url().to_string();
        server.has_api_key = false;
        app.record
            .store
            .upsert_server(&server)
            .expect("writes the hub row");
        app.record
            .store
            .set_setting(crate::seat::SEAT_SERVER_KEY, &server.id)
            .expect("records the seat server");
        app.record
            .store
            .set_setting(crate::seat::SEAT_LEASE_KEY, "test-seat-lease")
            .expect("records the seat lease");

        // The seat lease is the paired hub's chat credential, so the seat-paired
        // hub is a chat backend. A tokenless hub with no lease is a dead end.
        assert_eq!(
            crate::arm::seat_aware(&app.record.store, &server.id, None).as_deref(),
            Some("test-seat-lease"),
            "the seat lease is the bearer for the hub it is on"
        );
        assert_eq!(
            app.record
                .chat_server()
                .expect("a seat-leased hub is a usable chat backend")
                .id,
            server.id,
        );

        // New Chat opens a conversation and arms it on the seat-paired hub.
        open_conversation(&mut app, "c1");
        app.open_arm_form("c1");
        app.confirm_arm();
        assert!(
            pump(&mut app, |app| app.armed.contains_key("c1"), 5),
            "New Chat on a seat-paired hub opens a usable session: {:?}",
            app.notice
        );
        let minted = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session")
            .expect("POST /session");
        assert_eq!(
            minted.bearer.as_deref(),
            Some("test-seat-lease"),
            "the session is minted with the seat lease as the bearer"
        );

        // A message round-trips to a reply from the seat-paired hub.
        app.typed = "Tell me about Whelk".to_string();
        app.submit();
        let sent = hub
            .wait_for(std::time::Duration::from_secs(5), |it| {
                it.route().ends_with("/message")
            })
            .expect("the turn reached the hub");
        assert_eq!(
            sent.bearer.as_deref(),
            Some("test-seat-lease"),
            "the turn carries the seat lease as the bearer"
        );
        assert!(
            pump(
                &mut app,
                |app| app
                    .record
                    .store
                    .events("c1")
                    .map(|rows| rows
                        .iter()
                        .any(|row| row.payload.contains("hardware you own")))
                    .unwrap_or(false),
                5
            ),
            "the reply from the seat-paired hub folds into the open chat"
        );
        let transcript = app.record.transcript("c1").expect("readable");
        assert!(
            transcript
                .messages
                .iter()
                .any(|message| message.text().contains("hardware you own")),
            "the streamed reply is in the open transcript"
        );
    }

    #[test]
    fn the_probe_recognizes_a_whelk_server_and_reads_its_models() {
        let hub = whelk_server_client::fake::FakeHub::whelk_server(
            &["qwen3", "whelk/general"],
            Vec::new(),
        );
        let probed = probe(hub.base_url(), "").expect("a Whelk Server answers the probe");
        assert_eq!(probed.kind, whelk_record::store::KIND_WHELK_HUB);
        assert_eq!(
            probed.models,
            vec!["qwen3".to_string(), "whelk/general".to_string()],
            "a whelk/ route is a model to pick: the server routes it (RD-895)"
        );
    }

    #[test]
    fn the_arm_form_picks_the_server_and_the_model_and_arms_on_them() {
        let first = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], Vec::new());
        let second = whelk_server_client::fake::FakeHub::whelk_server(&["coder"], Vec::new());
        let mut app = headless();
        let mut server = hub_server_ws(Some("/srv/one"));
        server.base_url = first.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        let mut other = hub_server_ws(Some("/srv/two"));
        other.id = "srv-two".to_string();
        other.name = "Second".to_string();
        other.base_url = second.base_url().to_string();
        other.default_model = Some("coder".to_string());
        other.set_cached_models(&["coder".to_string(), "coder-large".to_string()]);
        app.record.store.upsert_server(&other).expect("row");
        open_conversation(&mut app, "c1");

        app.open_arm_form("c1");
        let Some(Overlay::Arm(form)) = &app.overlay else {
            panic!("the arm form is open");
        };
        assert_eq!(form.servers.len(), 2, "every agent server is offered");
        let start = form.server;
        app.arm_key(KeyCode::BackTab);
        app.arm_key(KeyCode::Right);
        let Some(Overlay::Arm(form)) = &app.overlay else {
            panic!("the arm form is open");
        };
        assert_ne!(
            form.server, start,
            "Right on the server field picks the next server"
        );
        let chosen = form.chosen().clone();
        assert_eq!(form.workspace, chosen.workspace.clone().unwrap_or_default());
        if chosen.id == "srv-two" {
            app.arm_key(KeyCode::Tab);
            app.arm_key(KeyCode::Tab);
            app.arm_key(KeyCode::Right);
            let Some(Overlay::Arm(form)) = &app.overlay else {
                panic!("the arm form is open");
            };
            assert_eq!(
                form.model, "coder-large",
                "Right on the model field offers the next model"
            );
        }
        let hub = if chosen.id == "srv-two" {
            &second
        } else {
            &first
        };
        app.confirm_arm();
        assert!(
            pump(&mut app, |app| app.armed.contains_key("c1"), 5),
            "{:?}",
            app.notice
        );
        assert!(
            hub.seen().iter().any(|it| it.route() == "/session"),
            "the session is minted on the chosen server"
        );
    }

    #[test]
    fn a_first_message_names_the_conversation_and_rename_changes_it() {
        let mut app = headless();
        app.start_conversation();
        app.typed = "  fix the\nflaky test  ".to_string();
        app.submit();
        assert_eq!(
            app.current().map(|it| it.title.clone()).as_deref(),
            Some("fix the flaky test")
        );

        app.open_rename();
        if let Some(Overlay::Rename(form)) = &mut app.overlay {
            form.title = "Flaky test hun".to_string();
        }
        app.key(KeyCode::Char('t'), KeyModifiers::NONE);
        app.key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.overlay.is_none(), "Enter saves and closes");
        assert_eq!(
            app.current().map(|it| it.title.clone()).as_deref(),
            Some("Flaky test hunt")
        );
    }

    #[test]
    fn a_reconnecting_session_says_so_in_the_status_bar() {
        assert_eq!(reconnecting_words(1, 300), "reconnecting: try 2 in 1s");
        assert_eq!(reconnecting_words(7, 30_000), "reconnecting: try 8 in 30s");
    }

    #[test]
    fn the_arm_form_lists_the_servers_mcp_servers_and_sends_the_picked_names() {
        let hub = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], Vec::new());
        let mut app = headless();
        let mut server = hub_server_ws(Some("/srv/work"));
        server.base_url = hub.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        open_conversation(&mut app, "c1");

        app.open_arm_form("c1");
        assert!(
            pump(
                &mut app,
                |app| matches!(&app.overlay, Some(Overlay::Arm(form)) if form.mcp.servers.len() == 2),
                5
            ),
            "the form reads GET /mcp/servers"
        );
        let Some(Overlay::Arm(form)) = &app.overlay else {
            panic!("the arm form closed");
        };
        assert!(
            form.mcp.picked.is_empty(),
            "no MCP server is picked until a person picks one"
        );
        let drawn: Vec<String> = mcp_pick_lines(&app.ledger, &form.mcp, true)
            .iter()
            .map(|line| line.to_string())
            .collect();
        assert!(
            drawn.iter().any(|line| line.trim() == MCP_PICK_HINT),
            "the picker says what a pick does, in the words every client uses: {drawn:?}"
        );
        for _ in 0..3 {
            app.arm_key(KeyCode::Tab);
        }
        app.arm_key(KeyCode::Down);
        app.arm_key(KeyCode::Char(' '));
        let Some(Overlay::Arm(form)) = &app.overlay else {
            panic!("the arm form closed");
        };
        assert!(
            form.mcp.picked.is_empty(),
            "a server that is not ready cannot be picked"
        );
        app.arm_key(KeyCode::Up);
        app.arm_key(KeyCode::Char(' '));
        let Some(Overlay::Arm(form)) = &app.overlay else {
            panic!("the arm form closed");
        };
        assert_eq!(
            form.rung
                .map(|rung| whelk_server_client::APPROVAL_RUNGS[rung]),
            Some("writes"),
            "the form opens on the rung of the recommended setup choice"
        );
        let drawn: Vec<String> = rung_lines(&app.ledger, form.rung, false)
            .iter()
            .map(|line| line.to_string())
            .collect();
        assert!(
            drawn.iter().any(|line| line.contains("Every change")),
            "{drawn:?}"
        );
        app.arm_key(KeyCode::BackTab);
        for _ in 0..5 {
            app.arm_key(KeyCode::Right);
        }
        app.confirm_arm();
        assert!(
            pump(&mut app, |app| app.armed.contains_key("c1"), 5),
            "{:?}",
            app.notice
        );
        let minted = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session")
            .expect("POST /session");
        assert_eq!(
            minted.json()["mcp_servers"],
            serde_json::json!(["scriptorium"])
        );
        assert_eq!(
            minted.json()["policy"],
            "network_only",
            "the picked rung is sent, and Right stops at the last rung"
        );
    }

    #[test]
    fn arming_mints_a_session_streams_its_events_and_answers_a_question() {
        use std::time::Duration;
        let question = serde_json::json!({
            "type": "permission_request",
            "request_id": "p1",
            "tool_call_id": "t1",
            "title": "Run rm -rf build?",
            "options": [
                { "id": "allow", "label": "Allow", "kind": "allow" },
                { "id": "deny", "label": "Deny", "kind": "deny" }
            ]
        });
        let hub = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], vec![question]);
        let mut app = headless();
        let mut server = hub_server_ws(Some("/srv/work"));
        server.base_url = hub.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        open_conversation(&mut app, "c1");

        // confirm_arm → begin_arm → drain_arming → start_driver
        app.open_arm_form("c1");
        app.confirm_arm();
        assert!(app.arming.contains_key("c1"), "the mint is in flight");
        assert!(
            pump(&mut app, |app| app.armed.contains_key("c1"), 5),
            "the session arms against the fake: {:?}",
            app.notice
        );
        assert_eq!(app.armed["c1"].session_id, "ses_1");
        let minted = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session")
            .expect("POST /session");
        assert_eq!(minted.json()["workspace"], "/srv/work");
        assert_eq!(minted.json()["model"], "qwen3");

        // drain_armed: the streamed question is written and folded, and the
        // write is acknowledged on the back-channel (the driver waits on it
        // before the next flush).
        assert!(
            pump(
                &mut app,
                |app| app.transcript.pending_permission.is_some(),
                5
            ),
            "the streamed question lands in the transcript"
        );
        let events = app.record.store.events("c1").expect("readable");
        assert!(
            events
                .iter()
                .any(|it| it.payload.contains("permission_request")),
            "the event is in the record"
        );

        // answer_permission: off the draw thread, one in flight, then quiet.
        app.answer_permission(0);
        assert!(app.answering.is_some());
        let answered = hub
            .wait_for(Duration::from_secs(5), |it| {
                it.route().contains("/permissions/")
            })
            .expect("the answer reached the fake");
        assert_eq!(answered.route(), "/session/ses_1/permissions/p1");
        assert_eq!(answered.json()["option_id"], "allow");
        assert!(pump(&mut app, |app| app.answering.is_none(), 5));
        assert_eq!(app.notice, None, "a taken answer says nothing");

        // submit on an armed conversation: the server-side mention is asked
        // on the send thread, then the turn goes to the session.
        app.typed = "look at @notes.md please".to_string();
        app.submit();
        assert!(
            app.sending.is_some(),
            "the send is in flight: {:?}",
            app.notice
        );
        let sent = hub
            .wait_for(Duration::from_secs(5), |it| {
                it.route().ends_with("/message")
            })
            .expect("the turn reached the fake");
        assert_eq!(sent.route(), "/session/ses_1/message");
        assert!(
            sent.json()["text"]
                .as_str()
                .unwrap_or("")
                .contains("look at"),
            "{}",
            sent.body
        );
        let asked = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session/ses_1/mentions")
            .expect("the mention was asked of the server");
        assert_eq!(asked.json()["mention"], "notes.md");
        assert!(pump(&mut app, |app| app.sending.is_none(), 5));
        assert!(app.typed.is_empty(), "a sent turn clears the composer");

        app.pending.push(whelk_record::attachment::Attachment {
            kind: whelk_core::document::DocumentKind::Image,
            mime_type: "image/png".to_string(),
            filename: Some("cat.png".to_string()),
            bytes: vec![1, 2, 3],
        });
        app.typed = "what is this".to_string();
        app.submit();
        let pictured = hub
            .wait_for(Duration::from_secs(5), |it| {
                it.route().ends_with("/message") && it.json()["text"] == "what is this"
            })
            .expect("the turn with a picture reached the fake");
        assert_eq!(pictured.json()["images"][0], "data:image/png;base64,AQID");
        assert!(pump(&mut app, |app| app.sending.is_none(), 5));

        app.typed = "/model qwen3-vl".to_string();
        app.submit();
        let changed = hub
            .wait_for(Duration::from_secs(5), |it| {
                it.route() == "/session/ses_1/model"
            })
            .expect("the model change reached the session");
        assert_eq!(changed.json()["model"], "qwen3-vl");
        assert!(pump(&mut app, |app| app.commanding.is_none(), 5));
        assert_eq!(
            app.notice,
            Some((
                "the next turn of this session uses qwen3-vl.".to_string(),
                false
            ))
        );
    }

    #[test]
    fn a_stream_the_server_refuses_stops_the_session_and_says_so() {
        let hub = whelk_server_client::fake::FakeHub::start(|seen| match seen.route() {
            "/app" => whelk_server_client::fake::Answer::ok(
                serde_json::json!({ "protocol": whelk_server_client::PROTOCOL }),
            ),
            _ => {
                whelk_server_client::fake::Answer::Json(404, serde_json::json!({ "error": "gone" }))
            }
        });
        let mut app = headless();
        open_conversation(&mut app, "c1");
        app.start_driver(
            "c1",
            crate::arm::Armed {
                session_id: "ses_9".to_string(),
                base_url: hub.base_url().to_string(),
                token: None,
                member: None,
                workspace: "/srv".to_string(),
            },
            whelk_server_client::session::FRESH,
        );
        assert!(app.armed.contains_key("c1"));
        assert!(
            pump(&mut app, |app| !app.armed.contains_key("c1"), 10),
            "three refused reconnects stop the tail, and drain_armed drops the session"
        );
        let (sentence, failed) = app.notice.clone().expect("the stop is said");
        assert!(failed, "{sentence}");
    }

    #[test]
    fn an_empty_first_run_draws_tuck_over_the_no_server_sentence_and_only_the_sentence_when_small()
    {
        let mut app = headless();
        let roomy = rendered(&mut app, 100, 40);
        assert!(roomy.contains("Add a server with ^N"), "{roomy}");
        assert!(roomy.contains('\u{2580}'), "{roomy}");
        let small = rendered(&mut app, 100, 14);
        assert!(small.contains("Add a server with ^N"), "{small}");
        assert!(!small.contains('\u{2580}'), "{small}");
    }

    fn parity_call(
        arguments: &str,
        status: Option<ToolCallStatus>,
        result: Option<&str>,
    ) -> ToolCallView {
        ToolCallView {
            id: whelk_core::event::ToolCallId("p1".into()),
            name: "notes.lookup".to_string(),
            arguments: arguments.to_string(),
            status,
            result: result.map(str::to_string),
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        }
    }

    fn header_of(call: &ToolCallView) -> String {
        tool_call_lines(call, &theme::LIGHT, false)[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn a_tool_with_no_summary_shows_its_arguments_and_a_call_that_never_ran_says_so() {
        let ran = header_of(&parity_call(
            r#"{ "query": "whelk launch" }"#,
            Some(ToolCallStatus::Completed),
            Some("found 2"),
        ));
        assert!(ran.contains(r#"{"query":"whelk launch"}"#), "{ran}");
        assert!(
            ran.contains('\u{2713}') && !ran.contains("not executed"),
            "{ran}"
        );
        let never = header_of(&parity_call("{}", Some(ToolCallStatus::Completed), None));
        assert!(
            never.contains("not executed") && !never.contains('\u{2713}'),
            "{never}"
        );
        let long = raw_arguments(&format!(r#"{{"text":"{}"}}"#, "x".repeat(200))).unwrap();
        assert_eq!(long.chars().count(), RAW_ARGUMENTS_CHARS + 1);
    }

    #[test]
    fn the_collapsed_footer_shows_the_model_and_time_and_hides_the_tokens() {
        let message = whelk_core::projection::TranscriptMessage {
            id: whelk_core::event::MessageId("a1".to_string()),
            role: Role::Assistant,
            model: Some("qwen2.5-coder".to_string()),
            server: Some("gpu-box".to_string()),
            supersedes: None,
            segments: vec![Segment::Text("Cut".to_string())],
            stop_reason: Some(whelk_core::event::StopReason::Natural),
            usage: Some(whelk_core::event::TokenUsage {
                prompt_tokens: Some(10),
                completion_tokens: Some(512),
                total_tokens: Some(522),
            }),
            error: None,
            started_at_ms: Some(1_000),
            mentions: Vec::new(),
            first_delta_at_ms: Some(1_000),
            ended_at_ms: Some(2_000),
            output_tokens: None,
        };
        let collapsed = message_footer(&message, false).expect("a footer");
        assert!(collapsed.contains("qwen2.5-coder"), "{collapsed}");
        assert!(collapsed.contains("1.0s"), "{collapsed}");
        assert!(!collapsed.contains("tokens"), "{collapsed}");
        assert!(!collapsed.contains("tok/s"), "{collapsed}");
        assert!(!collapsed.contains("gpu-box"), "{collapsed}");
    }

    #[test]
    fn the_expanded_footer_adds_the_server_tokens_and_rate() {
        let message = whelk_core::projection::TranscriptMessage {
            id: whelk_core::event::MessageId("a1".to_string()),
            role: Role::Assistant,
            model: Some("qwen2.5-coder".to_string()),
            server: Some("gpu-box".to_string()),
            supersedes: None,
            segments: vec![Segment::Text("Cut".to_string())],
            stop_reason: Some(whelk_core::event::StopReason::Natural),
            usage: Some(whelk_core::event::TokenUsage {
                prompt_tokens: Some(10),
                completion_tokens: Some(512),
                total_tokens: Some(522),
            }),
            error: None,
            started_at_ms: Some(1_000),
            mentions: Vec::new(),
            first_delta_at_ms: Some(1_000),
            ended_at_ms: Some(2_000),
            output_tokens: None,
        };
        let expanded = message_footer(&message, true).expect("a footer");
        assert!(expanded.contains("512 tokens"), "{expanded}");
        assert!(expanded.contains("512 tok/s"), "{expanded}");
        assert!(expanded.contains("on gpu-box"), "{expanded}");
        assert!(expanded.contains("1.0s"), "{expanded}");
    }

    #[test]
    fn the_footer_marks_a_cancel_when_collapsed_and_a_length_limit_when_expanded() {
        let mut message = whelk_core::projection::TranscriptMessage {
            id: whelk_core::event::MessageId("a1".to_string()),
            role: Role::Assistant,
            model: Some("qwen".to_string()),
            server: None,
            supersedes: None,
            segments: vec![Segment::Text("Cut".to_string())],
            stop_reason: Some(whelk_core::event::StopReason::Cancelled),
            usage: None,
            error: None,
            started_at_ms: None,
            mentions: Vec::new(),
            first_delta_at_ms: None,
            ended_at_ms: None,
            output_tokens: None,
        };
        assert!(message_footer(&message, false)
            .expect("a footer")
            .contains("stopped"));
        message.stop_reason = Some(whelk_core::event::StopReason::Length);
        assert!(message_footer(&message, true)
            .expect("a footer")
            .contains("hit length limit"));
        assert_eq!(message_footer(&message, false).as_deref(), Some("qwen"));
    }

    #[test]
    fn the_copy_escape_is_osc_52_with_the_answer_in_base64() {
        assert_eq!(osc52_copy("hi"), "\u{1b}]52;c;aGk=\u{7}");
    }

    #[test]
    fn the_agent_host_drops_the_scheme_and_the_path() {
        assert_eq!(host_of("http://gpu-box:41235/v1"), "gpu-box:41235");
        assert_eq!(host_of("gpu-box"), "gpu-box");
    }

    #[test]
    fn the_status_workspace_shows_the_name_not_the_full_path() {
        assert_eq!(workspace_name("/home/user/Whelk"), "Whelk");
        assert_eq!(workspace_name("/srv/work/repo/"), "repo");
        assert_eq!(workspace_name("repo"), "repo");
    }

    #[test]
    fn the_first_answer_carries_tuck_and_its_sentence_under_it() {
        let mut app = headless();
        app.transcript.messages = vec![whelk_core::projection::TranscriptMessage {
            id: whelk_core::event::MessageId("a1".to_string()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            segments: vec![Segment::Text("Hello.".to_string())],
            stop_reason: None,
            usage: None,
            error: None,
            started_at_ms: None,
            mentions: Vec::new(),
            first_delta_at_ms: None,
            ended_at_ms: None,
            output_tokens: None,
        }];
        let before = rendered(&mut app, 100, 40);
        assert!(
            !before.contains(crate::tuck::FIRST_ANSWER_SENTENCE),
            "{before}"
        );
        app.first_answer = Some("a1".to_string());
        let after = rendered(&mut app, 100, 40);
        assert!(
            after.contains(crate::tuck::FIRST_ANSWER_SENTENCE),
            "{after}"
        );
        assert!(after.contains('\u{2580}'), "{after}");
    }

    fn rendered(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height))
                .expect("a test terminal");
        terminal.draw(|frame| draw(frame, app)).expect("drew");
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|row| {
                (0..buffer.area.width)
                    .map(|column| buffer[(column, row)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn headless() -> App {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-tui-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("ui-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        let store = whelk_record::store::Store::open(&path, "test-key").expect("opens");
        App {
            record: Record { store },
            ledger: theme::appearance(Some("dark"), None),
            conversations: Vec::new(),
            selected: 0,
            transcript: whelk_core::projection::TranscriptState::default(),
            typed: String::new(),
            caret: None,
            approval_focus: false,
            aborting: None,
            notice: None,
            model_gap: None,
            backfilling: Vec::new(),
            netting: None,
            streaming: None,
            arriving: Vec::new(),
            overlay: None,
            picker: None,
            pending: Vec::new(),
            sending: None,
            follow_up_send: None,
            commanding: None,
            answering: None,
            responding_option: None,
            rewinding: None,
            transcript_rows: std::cell::RefCell::new(Vec::new()),
            brain_seen: std::cell::RefCell::new(Vec::new()),
            live: None,
            armed: std::collections::HashMap::new(),
            watching: None,
            arming: std::collections::HashMap::new(),
            needs_you: std::collections::HashSet::new(),
            transcript_scroll: None,
            transcript_bottom: 0,
            transcript_page: 0,
            tool_focus: None,
            seat_renew: None,
            tool_cards: std::cell::RefCell::new(std::collections::HashMap::new()),
            prose_streams: std::cell::RefCell::new(std::collections::HashMap::new()),
            answered: std::collections::HashMap::new(),
            recording: None,
            transcribing: None,
            meeting: None,
            meeting_transcribing: None,
            first_answer: None,
            retry_at: None,
            cloud_answered: std::collections::HashSet::new(),
            move_offer: whelk_server_client::move_offer::MoveOffer::default(),
            footer_detail: false,
            sync: None,
            sync_invite: None,
            sync_invite_probe: None,
            away: None,
            away_probe: None,
            policy_fetch: None,
            policy_roots: whelk_core::managed_policy::managed_policy_roots(),
        }
    }

    fn message(segments: Vec<Segment>) -> TranscriptMessage {
        let json = serde_json::json!({
            "id": "m1",
            "role": "assistant",
            "segments": segments,
            "stop_reason": null,
            "usage": null,
            "error": null,
        });
        serde_json::from_value(json).expect("a message")
    }

    #[test]
    fn the_history_carries_the_answer_channel_alone() {
        let folded = message(vec![
            Segment::Reasoning("let me think".to_string()),
            Segment::Text("42".to_string()),
        ]);
        assert_eq!(prose(&folded), "42");
    }

    #[test]
    fn a_message_with_no_prose_is_empty() {
        let folded = message(vec![Segment::Reasoning("only thinking".to_string())]);
        assert!(prose(&folded).is_empty());
    }

    #[test]
    fn ctrl_k_opens_the_command_palette_and_it_filters() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();

        app.key(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert!(
            matches!(app.overlay, Some(Overlay::Palette(_))),
            "^K opens the palette"
        );

        let all = app.palette_entries("");
        assert!(
            all.iter().any(|(_, hint, _)| hint == "chat"),
            "the palette lists conversations"
        );
        assert!(
            all.iter()
                .any(|(_, _, a)| matches!(a, PaletteAction::Connectors)),
            "and the actions, so Connectors is reachable without a Ctrl key of its own"
        );

        let workspace = app.palette_entries("workspace");
        assert!(
            workspace
                .iter()
                .all(|(label, _, _)| label.to_lowercase().contains("workspace")),
            "a query narrows the palette: {workspace:?}"
        );
    }

    #[test]
    fn ctrl_p_opens_the_presets_on_this_device() {
        let mut app = headless();
        app.record
            .store
            .upsert_preset(&preset("p1", "Code review"))
            .expect("writes");

        app.key(KeyCode::Char('p'), KeyModifiers::CONTROL);

        let Some(Overlay::Presets(picker)) = &app.overlay else {
            panic!("Ctrl-P opens the presets");
        };
        assert_eq!(picker.rows.len(), 1);
        assert_eq!(picker.rows[0].name, "Code review");
    }

    #[test]
    fn enter_on_a_preset_starts_a_conversation_carrying_its_ids() {
        let mut app = headless();
        let mut source = preset("p1", "Code review");
        source.system_prompt = "Read it as a reviewer.".to_string();
        source.model_id = Some("qwen3".to_string());
        source.connector_ids = vec!["fetch".to_string()];
        app.record.store.upsert_preset(&source).expect("writes");
        app.key(KeyCode::Char('p'), KeyModifiers::CONTROL);

        app.key(KeyCode::Enter, KeyModifiers::NONE);

        assert!(app.overlay.is_none(), "starting closes the list");
        let started = app
            .record
            .store
            .conversations()
            .expect("reads")
            .into_iter()
            .find(|it| it.title == "Code review")
            .expect("a conversation was started");
        assert_eq!(
            started.system_prompt.as_deref(),
            Some("Read it as a reviewer.")
        );
        assert_eq!(started.model_id.as_deref(), Some("qwen3"));
        assert_eq!(started.preset_connector_ids, vec!["fetch".to_string()]);
        assert_eq!(
            app.current().map(|it| it.id.clone()),
            Some(started.id),
            "and it is the one selected"
        );
    }

    #[test]
    fn a_second_overlay_key_closes_the_first() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(app.search().is_some());

        app.key(KeyCode::Char('p'), KeyModifiers::CONTROL);

        assert!(app.search().is_none(), "search closed");
        assert!(
            matches!(app.overlay, Some(Overlay::Presets(_))),
            "and the presets are open"
        );
    }

    #[test]
    fn a_character_at_the_presets_does_not_reach_the_search_query() {
        let mut app = headless();
        app.key(KeyCode::Char('p'), KeyModifiers::CONTROL);

        app.key(KeyCode::Char('z'), KeyModifiers::NONE);

        assert!(app.search().is_none());
        assert_eq!(app.typed, "", "and it does not reach the composer either");
    }

    #[test]
    fn an_unarmed_catalog_is_read_but_not_switched() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        app.overlay = Some(Overlay::Connectors(Connectors {
            session: ArmedTarget {
                base_url: "http://hub.local".to_string(),
                token: None,
                member: None,
                session_id: String::new(),
            },
            read_only: true,
            rows: vec![whelk_server_client::Connector {
                id: "notion".to_string(),
                display_name: "Notion".to_string(),
                badged: true,
                egress: whelk_core::connector_egress::ConnectorEgress::NoHost,
                enabled: false,
                auth: "not_required".to_string(),
                cost_micros: None,
                access: None,
            }],
            asked: true,
            unreadable: 0,
            selected: 0,
            pending: std::collections::HashMap::new(),
            answers,
            sender: sender.clone(),
            failed: false,
            mcp: Vec::new(),
            mcp_problem: None,
        }));

        app.toggle_connector();

        let Some(Overlay::Connectors(connectors)) = &app.overlay else {
            panic!("the overlay stays up");
        };
        assert!(
            !connectors.rows[0].enabled && connectors.pending.is_empty(),
            "nothing is switched without a session"
        );
        sender
            .send(ConnectorAnswer::Access(
                "notion".to_string(),
                Ok("read".to_string()),
            ))
            .unwrap();
        app.drain_connectors();
        let Some(Overlay::Connectors(connectors)) = &app.overlay else {
            panic!("the overlay stays up");
        };
        assert_eq!(connectors.rows[0].access.as_deref(), Some("read"));
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(sentence, _)| sentence.contains("palette")),
            "{:?}",
            app.notice
        );
    }

    #[test]
    fn a_connector_row_says_what_it_may_reach_and_never_where_it_runs() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        let mut reaching = connector("markets", false);
        reaching.egress = whelk_core::connector_egress::ConnectorEgress::Declared {
            hosts: vec!["api.frankfurter.dev".to_string()],
        };
        app.overlay = Some(Overlay::Connectors(Connectors {
            session: ArmedTarget {
                base_url: "http://hub.local".to_string(),
                token: None,
                member: None,
                session_id: "ses_1".to_string(),
            },
            read_only: false,
            rows: vec![reaching, connector("unknown", false)],
            asked: true,
            unreadable: 0,
            selected: 0,
            pending: std::collections::HashMap::new(),
            answers,
            sender,
            failed: false,
            mcp: Vec::new(),
            mcp_problem: None,
        }));

        let screen = rendered(&mut app, 140, 40);

        assert!(screen.contains("Reaches api.frankfurter.dev."), "{screen}");
        assert!(!screen.contains("ON YOUR SERVER"), "{screen}");
        assert_eq!(
            screen.matches("Reaches").count(),
            1,
            "a connector whose reach the server did not state claims nothing: {screen}"
        );
    }

    #[test]
    fn a_hub_that_offers_none_is_not_still_asking() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        app.overlay = Some(Overlay::Connectors(Connectors {
            session: ArmedTarget {
                base_url: "http://hub.local".to_string(),
                token: None,
                member: None,
                session_id: "ses_1".to_string(),
            },
            rows: Vec::new(),
            asked: false,
            unreadable: 0,
            selected: 0,
            pending: std::collections::HashMap::new(),
            answers,
            sender: sender.clone(),
            failed: false,
            read_only: false,
            mcp: Vec::new(),
            mcp_problem: None,
        }));
        sender
            .send(ConnectorAnswer::Catalog(
                whelk_server_client::ConnectorCatalog {
                    connectors: Vec::new(),
                    unreadable: 0,
                },
            ))
            .expect("sends");

        app.drain_connectors();

        let Some(Overlay::Connectors(connectors)) = &app.overlay else {
            panic!("still open");
        };
        assert!(connectors.asked, "the server answered");
        assert!(connectors.rows.is_empty(), "and it offers none");
    }

    #[test]
    fn the_arm_form_cycles_the_server_workspaces_it_was_handed() {
        let mut form = ArmForm {
            conversation: "c1".to_string(),
            servers: Vec::new(),
            server: 0,
            workspace: String::new(),
            model: String::new(),
            field: ArmField::Workspace,
            problem: None,
            known_workspaces: vec![
                whelk_server_client::KnownWorkspace {
                    path: "/src/whelk".to_string(),
                    source: "configured".to_string(),
                },
                whelk_server_client::KnownWorkspace {
                    path: "/src/other".to_string(),
                    source: "recent".to_string(),
                },
            ],
            workspace_loading: None,
            mcp: McpPick::default(),
            rung: None,
        };

        form.step_workspace(true);
        assert_eq!(
            form.workspace, "/src/whelk",
            "the configured workspace is offered first"
        );
        assert_eq!(form.workspace_source(), Some("configured"));

        form.step_workspace(true);
        assert_eq!(form.workspace, "/src/other");
        assert!(
            workspace_hint(&form).contains("a recent session"),
            "{}",
            workspace_hint(&form)
        );
    }

    #[test]
    fn the_connectors_view_lists_the_session_mcp_servers() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        app.overlay = Some(Overlay::Connectors(Connectors {
            session: ArmedTarget {
                base_url: "http://hub.local".to_string(),
                token: None,
                member: None,
                session_id: "ses_1".to_string(),
            },
            read_only: false,
            rows: Vec::new(),
            asked: true,
            unreadable: 0,
            selected: 0,
            pending: std::collections::HashMap::new(),
            answers,
            sender,
            failed: false,
            mcp: vec![
                whelk_server_client::NamedMcpServer {
                    name: "scriptorium".to_string(),
                    healthy: true,
                    problem: None,
                },
                whelk_server_client::NamedMcpServer {
                    name: "offline".to_string(),
                    healthy: false,
                    problem: Some("no token".to_string()),
                },
            ],
            mcp_problem: None,
        }));

        let screen = rendered(&mut app, 140, 40);
        assert!(screen.contains("MCP SERVERS"), "{screen}");
        assert!(screen.contains("scriptorium"), "{screen}");
        assert!(screen.contains("offline"), "{screen}");
        assert!(screen.contains("not reachable"), "{screen}");
    }

    #[test]
    fn two_refusals_revert_the_rows_they_belong_to() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        let mut pending = std::collections::HashMap::new();
        pending.insert("a".to_string(), false);
        pending.insert("b".to_string(), false);
        app.overlay = Some(Overlay::Connectors(Connectors {
            session: ArmedTarget {
                base_url: "http://hub.local".to_string(),
                token: None,
                member: None,
                session_id: "ses_1".to_string(),
            },
            rows: vec![connector("a", true), connector("b", true)],
            asked: true,
            unreadable: 0,
            selected: 0,
            pending,
            answers,
            sender: sender.clone(),
            failed: false,
            read_only: false,
            mcp: Vec::new(),
            mcp_problem: None,
        }));
        sender
            .send(ConnectorAnswer::Refused("a".to_string(), "no".to_string()))
            .expect("sends");
        sender
            .send(ConnectorAnswer::Refused("b".to_string(), "no".to_string()))
            .expect("sends");

        app.drain_connectors();

        let Some(Overlay::Connectors(connectors)) = &app.overlay else {
            panic!("still open");
        };
        assert!(!connectors.rows[0].enabled, "a went back");
        assert!(!connectors.rows[1].enabled, "and so did b");
    }

    #[test]
    fn enter_on_a_project_starts_a_conversation_in_it() {
        let mut app = headless();
        app.record
            .store
            .upsert_project(&whelk_record::store::Project {
                id: "pr1".to_string(),
                name: "Whelk".to_string(),
                system_prompt: "Know the tenets.".to_string(),
                created_at: 1,
                workspace: None,
            })
            .expect("writes");
        app.toggle_projects();

        app.key(KeyCode::Enter, KeyModifiers::NONE);

        let started = app
            .record
            .store
            .conversations()
            .expect("reads")
            .into_iter()
            .find(|it| it.title == "Whelk")
            .expect("a conversation was started");
        assert_eq!(started.system_prompt.as_deref(), Some("Know the tenets."));
        assert!(app.overlay.is_none(), "starting closes the list");
    }

    #[test]
    fn the_empty_projects_list_creates_a_project() {
        let mut app = headless();
        app.toggle_projects();
        let Some(Overlay::Projects(picker)) = &app.overlay else {
            panic!("the projects overlay is open");
        };
        assert!(picker.rows.is_empty(), "no project is on this device yet");

        app.key(KeyCode::Char('n'), KeyModifiers::NONE);
        for letter in "Notes".chars() {
            app.key(KeyCode::Char(letter), KeyModifiers::NONE);
        }
        app.key(KeyCode::Enter, KeyModifiers::NONE);

        let made = app
            .record
            .store
            .projects()
            .expect("reads")
            .into_iter()
            .find(|it| it.name == "Notes");
        assert!(made.is_some(), "n then a name creates the project");
        let Some(Overlay::Projects(picker)) = &app.overlay else {
            panic!("the list stays open with the new project");
        };
        assert!(picker.naming.is_none(), "the name entry is cleared");
        assert_eq!(picker.rows.len(), 1, "the new project shows in the list");
    }

    #[test]
    fn esc_cancels_the_project_name_entry_before_it_closes_the_list() {
        let mut app = headless();
        app.toggle_projects();
        app.key(KeyCode::Char('n'), KeyModifiers::NONE);
        app.key(KeyCode::Esc, KeyModifiers::NONE);
        let Some(Overlay::Projects(picker)) = &app.overlay else {
            panic!("the first Esc only cancels the name entry");
        };
        assert!(picker.naming.is_none(), "the name entry is cancelled");
        app.key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.overlay.is_none(), "a second Esc closes the list");
    }

    fn mentions(target: &str, candidates: &[&str], selected: usize) -> Mentions {
        Mentions {
            target: target.to_string(),
            candidates: candidates.iter().map(|it| it.to_string()).collect(),
            total: candidates.len() as u32,
            selected,
            asking: false,
            failed: false,
            answers: None,
        }
    }

    #[test]
    fn the_first_conversation_seeds_the_example_prompt() {
        let mut app = headless();
        assert!(
            app.conversations.is_empty(),
            "the harness starts before any conversation"
        );
        app.start_conversation();
        assert_eq!(
            app.typed,
            crate::ui::update::FIRST_RUN_EXAMPLE,
            "the first conversation seeds the example prompt into the composer, ready to send"
        );
    }

    #[test]
    fn the_composer_points_to_arming_only_when_a_chat_can_be_armed() {
        let mut app = headless();
        app.start_conversation();
        assert!(
            !app.can_arm_current(),
            "with no server to host a workspace, there is nothing to arm against"
        );
        assert!(
            composer_hints(&app).contains("palette"),
            "the idle hint stays the plain palette hint until a chat can be armed"
        );

        app.record
            .store
            .upsert_server(&hub_server_ws(None))
            .expect("row");
        assert!(
            app.can_arm_current(),
            "a Whelk Server on the roster makes the open chat armable"
        );
        assert!(
            composer_hints(&app).contains("add a workspace"),
            "the composer points to arming as a visible hint when the chat can be armed"
        );

        app.toggle_armed();
        assert!(
            matches!(app.overlay, Some(Overlay::Arm(_))),
            "the visible arm entry opens the add-a-workspace form, no gesture required"
        );
    }

    #[test]
    fn typing_a_mention_with_nothing_armed_opens_no_picker() {
        let mut app = headless();
        app.key(KeyCode::Char('@'), KeyModifiers::NONE);
        app.key(KeyCode::Char('s'), KeyModifiers::NONE);

        assert_eq!(app.typed, "@s");
        assert!(app.picker.is_none());
    }

    #[test]
    fn esc_closes_the_picker_before_it_means_quit() {
        let mut app = headless();
        app.picker = Some(mentions("src", &["src/main.rs"], 0));

        let quit = app.key(KeyCode::Esc, KeyModifiers::NONE);

        assert!(!quit, "Esc with a picker open must not quit");
        assert!(app.picker.is_none(), "and it must close the picker");
        assert!(
            !app.key(KeyCode::Esc, KeyModifiers::NONE),
            "Esc never quits from the main screen; ^C does"
        );
    }

    #[test]
    fn a_worker_that_dies_stops_the_picker_asking() {
        let mut app = headless();
        let (sender, answers) = std::sync::mpsc::channel();
        app.picker = Some(Mentions {
            target: "src".to_string(),
            candidates: Vec::new(),
            total: 0,
            selected: 0,
            asking: true,
            failed: false,
            answers: Some(answers),
        });
        drop(sender);

        app.drain_picker();

        let picker = app.picker.as_ref().expect("still open");
        assert!(!picker.asking, "it is no longer asking");
        assert!(picker.failed, "and it says the server could not be asked");
    }

    #[test]
    fn sending_closes_the_picker() {
        let mut app = headless();
        app.typed = "@src/main.rs go".to_string();
        app.picker = Some(mentions("src/main.rs", &["src/main.rs"], 0));

        app.key(KeyCode::Enter, KeyModifiers::NONE);

        assert!(app.picker.is_none());
    }

    #[test]
    fn tab_writes_the_chosen_path_into_the_composer() {
        let mut app = headless();
        app.typed = "look at @sr".to_string();
        app.picker = Some(mentions("sr", &["src/main.rs", "src/lib.rs"], 1));

        app.key(KeyCode::Tab, KeyModifiers::NONE);

        assert_eq!(app.typed, "look at @src/lib.rs ");
        assert!(app.picker.is_none(), "choosing closes the list");
    }

    #[test]
    fn the_arrows_move_the_picker_while_it_is_open() {
        let mut app = headless();
        app.picker = Some(mentions("", &["a", "b"], 0));

        app.key(KeyCode::Down, KeyModifiers::NONE);

        assert_eq!(app.picker.as_ref().expect("open").selected, 1);
        assert_eq!(app.selected, 0, "the conversation list must not move");
    }

    #[test]
    fn ctrl_o_attaches_the_file_the_line_names() {
        let mut app = headless();
        let path =
            std::env::temp_dir().join(format!("whelk-tui-attach-{}.txt", std::process::id()));
        std::fs::write(&path, b"a whelk is a sea snail").expect("writes");
        app.typed = path.to_string_lossy().to_string();

        app.key(KeyCode::Char('o'), KeyModifiers::CONTROL);

        assert_eq!(app.pending.len(), 1);
        assert_eq!(app.typed, "", "the path is not left in the composer");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_path_that_is_not_there_is_said() {
        let mut app = headless();
        app.typed = "/no/such/file.txt".to_string();

        app.key(KeyCode::Char('o'), KeyModifiers::CONTROL);

        assert!(app.pending.is_empty());
        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(sentence.contains("could not be read"), "{sentence}");
        assert!(failed);
    }

    #[test]
    fn a_file_over_the_ceiling_is_refused_with_the_number() {
        let mut app = headless();
        let path = std::env::temp_dir().join(format!("whelk-tui-big-{}.bin", std::process::id()));
        let too_big = vec![0u8; (whelk_record::attachment::MAX_ATTACHMENT_BYTES + 1) as usize];
        std::fs::write(&path, &too_big).expect("writes");
        app.typed = path.to_string_lossy().to_string();

        app.key(KeyCode::Char('o'), KeyModifiers::CONTROL);

        assert!(app.pending.is_empty());
        let (sentence, _) = app.notice.as_ref().expect("a notice");
        assert!(sentence.contains("20 MB"), "{sentence}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_file_the_client_cannot_attach_says_so() {
        let mut app = headless();
        let path = std::env::temp_dir().join(format!("whelk-tui-clip-{}.mp4", std::process::id()));
        std::fs::write(&path, b"\x00\x00\x00\x18ftyp").expect("writes");
        app.typed = path.to_string_lossy().to_string();

        app.key(KeyCode::Char('o'), KeyModifiers::CONTROL);

        assert!(app.pending.is_empty());
        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(sentence.contains("not an image"), "{sentence}");
        assert!(failed);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ctrl_o_with_an_empty_line_says_what_it_wants() {
        let mut app = headless();

        app.key(KeyCode::Char('o'), KeyModifiers::CONTROL);

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(sentence.contains("type a path"), "{sentence}");
        assert!(
            sentence.contains("no camera"),
            "the terminal states the camera platform limit:\n{sentence}"
        );
        assert!(!failed, "nothing failed: nothing was named");
    }

    #[test]
    fn ctrl_e_exports_the_conversation_to_a_typed_path() {
        let mut app = headless();
        seed(&mut app, "c-export");
        let events = chat::user_turn_with_mentions("what does this do", Vec::new());
        let batch: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let json = serde_json::to_string(event).ok()?;
                let value: serde_json::Value = serde_json::from_str(&json).ok()?;
                Some((value.get("type")?.as_str()?.to_string(), json))
            })
            .collect();
        app.record
            .store
            .append_batch("c-export", 1, &batch)
            .expect("writes");

        let out = std::env::temp_dir().join(format!("whelk-tui-export-{}.md", std::process::id()));
        let _ = std::fs::remove_file(&out);

        app.typed = out.display().to_string();
        confirm(&mut app, Destructive::Export);

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(!failed, "{sentence}");
        assert!(sentence.contains("exported to"), "{sentence}");
        assert!(out.is_file(), "the file was not written");
        assert!(
            app.typed.is_empty(),
            "a typed path is consumed, like Ctrl-O's"
        );

        let written = std::fs::read_to_string(&out).expect("readable");
        assert!(
            !written.trim().is_empty(),
            "an empty export is a refused log"
        );
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn the_json_export_writes_the_same_transcript_as_json() {
        let mut app = headless();
        seed(&mut app, "c-export-json");
        let events = chat::user_turn_with_mentions("what does this do", Vec::new());
        let batch: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let json = serde_json::to_string(event).ok()?;
                let value: serde_json::Value = serde_json::from_str(&json).ok()?;
                Some((value.get("type")?.as_str()?.to_string(), json))
            })
            .collect();
        app.record
            .store
            .append_batch("c-export-json", 1, &batch)
            .expect("writes");

        let out =
            std::env::temp_dir().join(format!("whelk-tui-export-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&out);
        app.typed = out.display().to_string();
        confirm(&mut app, Destructive::ExportJson);

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(!failed, "{sentence}");
        assert!(sentence.contains("exported to"), "{sentence}");
        assert!(out.is_file(), "the file was not written");
        let written = std::fs::read_to_string(&out).expect("readable");
        let document: serde_json::Value = serde_json::from_str(&written).expect("valid JSON");
        assert!(
            document["messages"].is_array(),
            "the JSON export holds the messages: {written}"
        );
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn an_unreadable_conversation_says_so_rather_than_writing_nothing() {
        let mut app = headless();
        seed(&mut app, "c-empty");
        app.record
            .store
            .append_batch(
                "c-empty",
                1,
                &[("message_start".to_string(), "not json at all".to_string())],
            )
            .expect("writes");
        let out = std::env::temp_dir().join(format!("whelk-tui-empty-{}.md", std::process::id()));
        let _ = std::fs::remove_file(&out);
        app.typed = out.display().to_string();

        confirm(&mut app, Destructive::Export);

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(failed, "a refused log is a failure: {sentence}");
        assert!(sentence.contains("could not be read"), "{sentence}");
        assert!(!out.exists(), "no blank file is written");
        assert_eq!(
            app.typed,
            out.display().to_string(),
            "the line stays, because nothing was written"
        );
    }

    #[test]
    fn no_conversation_open_says_that_instead() {
        let mut app = headless();
        confirm(&mut app, Destructive::Export);
        let (sentence, _) = app.notice.as_ref().expect("a notice");
        assert!(sentence.contains("no chat"), "{sentence}");
    }

    #[test]
    fn a_command_is_read_rather_than_sent_to_the_model() {
        let mut app = headless();
        seed(&mut app, "c-cmd");
        app.typed = "/lop fix the tests".to_string();
        app.submit();

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(failed, "an unknown command is a refusal");
        assert!(sentence.contains("there is no /lop command"), "{sentence}");
        assert_eq!(
            app.typed, "/lop fix the tests",
            "the mistyped line stays, so it can be corrected"
        );
    }

    #[test]
    fn a_hub_command_off_a_hub_says_so() {
        let mut app = headless();
        seed(&mut app, "c-nohub");
        for line in ["/stop", "/spend"] {
            app.typed = line.to_string();
            app.submit();
            let (sentence, failed) = app.notice.as_ref().expect("a notice");
            assert!(failed, "{line}: {sentence}");
            assert!(sentence.contains("no workspace"), "{line}: {sentence}");
        }
    }

    #[test]
    fn model_switches_this_conversation() {
        let mut app = headless();
        seed(&mut app, "c-model");
        app.typed = "/model qwen3".to_string();
        app.submit();

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(!failed, "{sentence}");
        assert!(sentence.contains("qwen3"), "{sentence}");
        assert!(app.typed.is_empty(), "the line is consumed once it acted");
        assert_eq!(
            app.record
                .store
                .conversation_by_id("c-model")
                .expect("reads")
                .expect("row")
                .model_id
                .as_deref(),
            Some("qwen3")
        );
    }

    #[test]
    fn effort_switches_this_conversation() {
        let mut app = headless();
        seed(&mut app, "c-effort");
        app.typed = "/effort high".to_string();
        app.submit();

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(!failed, "{sentence}");
        assert!(sentence.contains("high"), "{sentence}");
        assert!(app.typed.is_empty(), "the line is consumed once it acted");
        assert_eq!(
            app.record
                .store
                .conversation_by_id("c-effort")
                .expect("reads")
                .expect("row")
                .reasoning_effort
                .as_deref(),
            Some("high")
        );
    }

    #[test]
    fn research_switches_this_conversation() {
        let mut app = headless();
        seed(&mut app, "c-research");
        app.typed = "/research on".to_string();
        app.submit();

        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(!failed, "{sentence}");
        assert!(app.typed.is_empty(), "the line is consumed once it acted");
        assert_eq!(
            app.turn_task("c-research", "anything at all"),
            whelk_core::routing::RouterTask::Research,
            "research on forces the research task regardless of the draft"
        );

        app.typed = "/research off".to_string();
        app.submit();
        assert_ne!(
            app.turn_task("c-research", "a plain hello"),
            whelk_core::routing::RouterTask::Research,
            "research off lets the classifier choose"
        );
    }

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
        let root = std::env::temp_dir().join(format!("whelk-tui-grant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp folder");
        std::fs::write(root.join("plan.md"), "the plan").expect("a file");
        let grants = vec![grant_at("notes", &root)];

        let one = resolve_against_grants(&grants, "notes", "notes/plan.md").expect("a snapshot");
        assert_eq!(one.mention, "notes/plan.md", "recorded as it was typed");
        assert_eq!(one.text, "the plan");

        let whole = resolve_against_grants(&grants, "notes", "notes").expect("a snapshot");
        assert!(whole.text.contains("the plan"), "{}", whole.text);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mention_cannot_climb_out_of_its_grant() {
        let root = std::env::temp_dir().join(format!("whelk-tui-jail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp folder");
        std::fs::write(root.join("inside.txt"), "in").expect("a file");
        let grants = vec![grant_at("notes", &root)];

        assert!(resolve_against_grants(&grants, "notes", "notes/../../etc/passwd").is_none());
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
    fn a_slash_reaches_the_composer_and_not_the_search() {
        let mut app = headless();
        app.key(KeyCode::Char('/'), KeyModifiers::NONE);
        app.key(KeyCode::Char('s'), KeyModifiers::NONE);
        assert!(app.search().is_none(), "a slash must not open search");
        assert_eq!(app.typed, "/s");
    }

    #[test]
    fn search_takes_the_keys_while_it_is_open() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(app.search().is_some(), "Ctrl-F opens search");
        app.key(KeyCode::Char('t'), KeyModifiers::NONE);
        assert_eq!(
            app.search().expect("open").query,
            "t",
            "a character must reach the query"
        );
        assert!(app.typed.is_empty(), "and never the composer");
    }

    #[test]
    fn a_failed_search_is_not_reported_as_no_matches() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        let search = app.search_mut().expect("open");
        search.query = "spring".to_string();
        search.failed = true;
        search.results.truncated = true;
        app.run_search();
        let search = app.search().expect("open");
        assert!(!search.failed, "a search that ran clears the flag");
        assert!(
            !search.results.truncated,
            "and the stale truncation with it"
        );
    }

    #[test]
    fn opening_a_hit_that_is_not_in_the_record_says_so() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        let search = app.search_mut().expect("open");
        search.results.hits.push(whelk_record::search::Hit {
            conversation_id: "gone".to_string(),
            conversation_title: "Gone".to_string(),
            when_ms: None,
            role: Role::Assistant,
            snippet: "…".to_string(),
        });
        app.open_hit();
        assert!(app.search().is_none(), "the overlay closes either way");
        let (sentence, failed) = app.notice.as_ref().expect("a notice");
        assert!(*failed, "and it is a failure");
        assert!(sentence.contains("no longer in the record"), "{sentence}");
    }

    #[test]
    fn escape_closes_the_search_and_does_not_quit() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        let ended = app.key(KeyCode::Esc, KeyModifiers::NONE);
        assert!(!ended, "Esc in search must not end the program");
        assert!(app.search().is_none(), "and must close the overlay");
        assert!(
            !app.key(KeyCode::Esc, KeyModifiers::NONE),
            "a second Esc on the main screen is not quit either; ^C is"
        );
        assert!(app.notice.is_some_and(|(text, _)| text.contains("^C")));
    }

    #[test]
    fn control_b_starts_a_conversation_and_selects_it() {
        let mut app = headless();
        assert!(app.conversations.is_empty());
        app.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
        assert_eq!(app.conversations.len(), 1);
        assert_eq!(app.current().map(|it| it.title.as_str()), Some("New chat"));
        app.typed = "hello".to_string();
        app.submit();
        assert!(
            app.notice
                .as_ref()
                .is_none_or(|(text, _)| !text.contains("no conversation")),
            "{:?}",
            app.notice
        );
    }

    #[test]
    fn a_command_during_a_turn_is_refused_and_keeps_the_text() {
        let mut app = headless();
        let (_keep, receiver) = std::sync::mpsc::channel();
        app.sending = Some(receiver);
        app.typed = "/spend".to_string();
        app.submit();
        assert_eq!(app.typed, "/spend", "the composer keeps what was typed");
        assert!(app
            .notice
            .is_some_and(|(text, _)| text.contains("in flight")));
    }

    #[test]
    fn a_turn_cut_mid_reply_shows_reconnecting_and_keeps_the_whole_answer() {
        let mut app = headless();
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: "c-1".to_string(),
                title: "c-1".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        app.conversations = app.record.conversations().expect("reads");
        app.selected = 0;
        let (updates, receiver) = std::sync::mpsc::channel();
        app.streaming = Some(Turn {
            conversation: "c-1".to_string(),
            cloud: false,
            updates: receiver,
            waiting: false,
            supersedes: None,
        });
        let decoder =
            whelk_core::stream_decoder::ChatStreamDecoder::new("a1".to_string(), "m".to_string());
        let say = |bytes: &str| -> Vec<Update> {
            decoder
                .push(bytes.as_bytes().to_vec())
                .into_iter()
                .map(Update::Event)
                .collect()
        };
        for update in say(
            "data: {\"choices\":[{\"delta\":{\"content\":\"before the drop, \"}}]}\n\ndata: {\"cho",
        ) {
            updates.send(update).expect("open");
        }
        updates.send(Update::Reconnecting(1)).expect("open");
        assert!(app.drain());
        assert!(
            app.notice
                .as_ref()
                .is_some_and(|(said, error)| said.contains("Reconnecting") && !error),
            "{:?}",
            app.notice
        );

        for update in say("ices\":[{\"delta\":{\"content\":\"after it.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n") {
            updates.send(update).expect("open");
        }
        for json in decoder.finish("completed".to_string()) {
            updates.send(Update::Event(json)).expect("open");
        }
        updates.send(Update::Done).expect("open");
        assert!(app.drain());

        assert!(app.notice.is_none(), "{:?}", app.notice);
        let state = app.record.transcript("c-1").expect("reads");
        assert_eq!(
            state.messages.last().map(|message| message.text()),
            Some("before the drop, after it.".to_string())
        );
    }

    #[test]
    fn a_retried_reply_replaces_the_reply_it_retries() {
        let mut app = headless();
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: "c-1".to_string(),
                title: "c-1".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        let earlier = [
            r#"{"type":"message_start","message_id":"u1","role":"user"}"#,
            r#"{"type":"message_delta","message_id":"u1","channel":"text","text":"hello"}"#,
            r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#,
            r#"{"type":"message_start","message_id":"a0","role":"assistant"}"#,
            r#"{"type":"message_delta","message_id":"a0","channel":"text","text":"half an"}"#,
            r#"{"type":"message_end","message_id":"a0","stop_reason":"cancelled"}"#,
        ];
        let batch: Vec<(String, String)> = earlier
            .iter()
            .map(|json| {
                let value: serde_json::Value = serde_json::from_str(json).expect("json");
                (
                    value["type"].as_str().expect("type").to_string(),
                    json.to_string(),
                )
            })
            .collect();
        app.record
            .store
            .append_batch("c-1", 1, &batch)
            .expect("writes");
        app.conversations = app.record.conversations().expect("reads");
        app.selected = 0;

        let (updates, receiver) = std::sync::mpsc::channel();
        app.streaming = Some(Turn {
            conversation: "c-1".to_string(),
            cloud: false,
            updates: receiver,
            waiting: false,
            supersedes: Some("a0".to_string()),
        });
        let decoder =
            whelk_core::stream_decoder::ChatStreamDecoder::new("a1".to_string(), "m".to_string());
        let reply = "data: {\"choices\":[{\"delta\":{\"content\":\"a whole answer\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        for json in decoder.push(reply.as_bytes().to_vec()) {
            updates.send(Update::Event(json)).expect("open");
        }
        for json in decoder.finish("completed".to_string()) {
            updates.send(Update::Event(json)).expect("open");
        }
        updates.send(Update::Done).expect("open");
        assert!(app.drain());

        let state = app.record.transcript("c-1").expect("reads");
        let texts: Vec<String> = state
            .messages
            .iter()
            .map(|message| message.text())
            .collect();
        assert_eq!(
            texts,
            vec!["hello".to_string(), "a whole answer".to_string()]
        );
    }

    #[test]
    fn a_permission_request_elsewhere_marks_the_conversation_as_needing_you() {
        let mut app = headless();
        for id in ["c-here", "c-there"] {
            app.record
                .store
                .create_conversation(&whelk_record::store::Conversation {
                    id: id.to_string(),
                    title: id.to_string(),
                    created_at: 1,
                    updated_at: 1,
                    pinned: false,
                    server_id: None,
                    model_id: None,
                    system_prompt: None,
                    reasoning_effort: None,
                    preset_connector_ids: Vec::new(),
                })
                .expect("writes");
        }
        app.conversations = app.record.conversations().expect("reads");
        app.selected = app
            .conversations
            .iter()
            .position(|it| it.id == "c-here")
            .expect("here");
        let (updates_tx, updates_rx) = std::sync::mpsc::channel();
        let (written_tx, _written_rx) = std::sync::mpsc::channel();
        app.armed.insert(
            "c-there".to_string(),
            ArmedSession {
                session_id: "ses_1".to_string(),
                base_url: "http://127.0.0.1:1".to_string(),
                token: None,
                member: None,
                workspace: "/tmp".to_string(),
                updates: updates_rx,
                written: written_tx,
                reconnecting: None,
            },
        );
        let request = serde_json::json!({
            "type": "permission_request",
            "request_id": "req_1",
            "title": "Run ls",
            "options": [{ "option_id": "once", "label": "Allow once" }],
        })
        .to_string();
        updates_tx
            .send(whelk_server_client::session::AgentUpdate::Write {
                events: vec![request],
                cursor: Some(1),
            })
            .expect("sends");
        app.drain_armed();
        assert!(app.needs_you.contains("c-there"), "{:?}", app.needs_you);
        app.selected = app
            .conversations
            .iter()
            .position(|it| it.id == "c-there")
            .expect("there");
        app.load_selected();
        assert!(app.needs_you.is_empty(), "selecting it clears the mark");
    }

    #[test]
    fn a_paste_keeps_its_newlines_and_the_composer_grows() {
        let mut app = headless();
        app.paste("line one\r\nline two\nline three");
        assert_eq!(app.typed, "line one\nline two\nline three");
        assert_eq!(composer_height(&app), 5);
        app.typed.clear();
        assert_eq!(composer_height(&app), 3);
    }

    #[test]
    fn a_price_reads_as_dollars() {
        assert_eq!(dollars(20_000), "$0.02");
        assert_eq!(dollars(1_500), "$0.0015");
        assert_eq!(dollars(2_000_000), "$2.00");
    }

    #[test]
    fn control_c_still_ends_the_program_from_search() {
        let mut app = headless();
        app.key(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(app.key(KeyCode::Char('c'), KeyModifiers::CONTROL));
    }

    #[test]
    fn several_text_segments_join_without_a_separator() {
        let folded = message(vec![
            Segment::Text("a whelk ".to_string()),
            Segment::Text("is a sea snail".to_string()),
        ]);
        assert_eq!(prose(&folded), "a whelk is a sea snail");
    }

    #[test]
    fn the_status_bar_names_the_selected_conversation() {
        let mut app = headless();
        for index in 0..20 {
            app.conversations.push(whelk_record::store::Conversation {
                id: format!("c{index}"),
                title: format!("conversation {index:02}"),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            });
        }

        app.selected = 0;
        let top = rendered(&mut app, 80, 12);
        assert!(
            top.contains("conversation 00") && top.contains("(1/20)"),
            "the status bar names the selected conversation and its place:\n{top}"
        );

        app.selected = 19;
        let bottom = rendered(&mut app, 80, 12);
        assert!(
            bottom.contains("conversation 19") && bottom.contains("(20/20)"),
            "moving the selection updates the status bar:\n{bottom}"
        );
    }

    #[test]
    fn a_long_transcript_is_read_from_its_end_and_can_be_paged_back() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();
        for index in 0..40 {
            app.transcript
                .messages
                .push(message(vec![Segment::Text(format!("line {index:02}"))]));
        }

        let first = rendered(&mut app, 80, 14);
        assert!(first.contains("line 39"), "the end is drawn:\n{first}");
        assert!(!first.contains("line 00"), "the top is not:\n{first}");

        for _ in 0..20 {
            app.scroll_transcript(true);
            let _ = rendered(&mut app, 80, 14);
        }
        let back = rendered(&mut app, 80, 14);
        assert!(
            back.contains("line 00"),
            "paging back reaches the top:\n{back}"
        );
        assert!(
            app.transcript_scroll.is_some(),
            "and a person who scrolled is no longer following the end"
        );

        for _ in 0..40 {
            app.scroll_transcript(false);
            let _ = rendered(&mut app, 80, 14);
        }
        assert_eq!(
            app.transcript_scroll, None,
            "reaching the end releases the scroll"
        );
        let ended = rendered(&mut app, 80, 14);
        assert!(
            ended.contains("line 39"),
            "and the end is drawn again:\n{ended}"
        );
    }

    #[test]
    fn following_the_end_puts_the_last_line_on_the_last_row() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();
        let prose = "aaaa bbbb cccc dddd eeee ffffff";
        assert_eq!(prose.len(), 31, "the case depends on this width");
        for _ in 0..12 {
            app.transcript
                .messages
                .push(message(vec![Segment::Text(prose.to_string())]));
        }
        app.transcript
            .messages
            .push(message(vec![Segment::Text("THE-LAST-LINE".to_string())]));

        let height: u16 = 16;
        let width: u16 = 60;
        let screen = rendered(&mut app, width, height);
        let rows: Vec<&str> = screen.lines().collect();

        let at = rows.iter().position(|row| row.contains("THE-LAST-LINE"));
        let at = at.unwrap_or_else(|| panic!("the end is never reached:\n{screen}"));

        let last_interior = usize::from(height) - 5;
        assert!(
            at + 1 >= last_interior,
            "the last line sits at row {at}, and the pane's last interior row is \
             {last_interior}: the view is scrolled past the end, so the newest \
             content drifts up with blank rows beneath it.\n{screen}"
        );
    }

    #[test]
    fn a_streaming_turn_is_followed_only_when_nobody_scrolled() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();
        let say = |app: &mut App, text: String| {
            app.transcript
                .messages
                .push(message(vec![Segment::Text(text)]));
        };
        for index in 0..40 {
            say(&mut app, format!("line {index:02}"));
        }
        let _ = rendered(&mut app, 80, 14);

        say(&mut app, "the newest line".to_string());
        let following = rendered(&mut app, 80, 14);
        assert!(
            following.contains("the newest line"),
            "an arriving answer is followed:\n{following}"
        );

        app.scroll_transcript(true);
        let _ = rendered(&mut app, 80, 14);
        let before = rendered(&mut app, 80, 14);
        say(&mut app, "a later line".to_string());
        let after = rendered(&mut app, 80, 14);
        assert_eq!(
            before, after,
            "a turn arriving while somebody reads back does not move the screen"
        );
    }

    fn seed(app: &mut App, id: &str) {
        app.record
            .store
            .create_conversation(&whelk_record::store::Conversation {
                id: id.to_string(),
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
            .expect("row");
        app.conversations = app.record.store.conversations().expect("reads");
        app.selected = 0;
    }

    fn stored(kind: &str, json: serde_json::Value) -> (String, String) {
        (kind.to_string(), json.to_string())
    }

    #[test]
    fn a_batch_folds_onto_the_live_state_and_matches_a_fold_from_the_start() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();
        let start = stored(
            "message_start",
            serde_json::json!({"type":"message_start","message_id":"m1","role":"assistant"}),
        );
        let delta = |text: &str| {
            stored(
                "message_delta",
                serde_json::json!({"type":"message_delta","message_id":"m1","channel":"text","text":text}),
            )
        };
        app.record
            .store
            .append_batch("c1", 10, &[start, delta("Hello")])
            .expect("appended");
        app.refold("c1");
        app.record
            .store
            .append_batch("c1", 11, &[delta(", world")])
            .expect("appended");
        app.refold("c1");
        assert_eq!(app.live.as_ref().map(|live| live.stored), Some(3));
        assert_eq!(app.transcript, app.record.transcript("c1").expect("folds"));
        assert_eq!(prose(&app.transcript.messages[0]), "Hello, world");

        app.arriving.push(whelk_record::store::StoredEvent {
            seq: 0,
            timestamp: 12,
            payload: delta("!").1,
        });
        app.refold("c1");
        app.commit("c1");
        app.refold("c1");
        assert_eq!(app.live.as_ref().map(|live| live.stored), Some(4));
        assert_eq!(prose(&app.transcript.messages[0]), "Hello, world!");
        assert_eq!(app.transcript, app.record.transcript("c1").expect("folds"));
    }

    #[test]
    fn a_row_merged_below_the_live_seq_folds_the_log_again() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.load_selected();
        app.record
            .store
            .append_batch(
                "c1",
                10,
                &[stored(
                    "message_start",
                    serde_json::json!({"type":"message_start","message_id":"m1","role":"assistant"}),
                )],
            )
            .expect("appended");
        app.refold("c1");
        app.live.as_mut().expect("live").stored = 0;
        app.refold("c1");
        assert_eq!(
            app.live.as_ref().map(|live| live.stored),
            Some(1),
            "a count the live fold does not explain starts the fold over"
        );
        assert_eq!(app.transcript, app.record.transcript("c1").expect("folds"));
    }

    fn confirm(app: &mut App, action: Destructive) {
        app.ask(action);
        app.key(KeyCode::Char('y'), KeyModifiers::NONE);
    }

    fn type_line(app: &mut App, text: &str) {
        for typed in text.chars() {
            app.key(KeyCode::Char(typed), KeyModifiers::NONE);
        }
    }

    #[test]
    fn the_readline_keys_edit_the_message_and_reach_nothing_else() {
        let mut app = headless();
        seed(&mut app, "c1");
        seed(&mut app, "c2");
        let selected = app.selected;
        type_line(&mut app, "world");
        app.key(KeyCode::Char('a'), KeyModifiers::CONTROL);
        type_line(&mut app, "hello ");
        app.key(KeyCode::Char('e'), KeyModifiers::CONTROL);
        type_line(&mut app, "!");
        assert_eq!(app.typed, "hello world!");

        app.key(KeyCode::Char('j'), KeyModifiers::CONTROL);
        type_line(&mut app, "second");
        app.key(KeyCode::Up, KeyModifiers::NONE);
        app.key(KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(app.typed, "world!\nsecond");
        app.key(KeyCode::Down, KeyModifiers::NONE);
        app.key(KeyCode::End, KeyModifiers::NONE);
        app.key(KeyCode::Enter, KeyModifiers::ALT);
        type_line(&mut app, "third");
        assert_eq!(app.typed, "world!\nsecond\nthird");

        assert_eq!(
            app.selected, selected,
            "Up and Down never switch the conversation"
        );
        assert!(app.overlay.is_none(), "no key opened a confirm or a panel");
        assert!(app.rewinding.is_none() && app.armed.is_empty());
        assert!(app.notice.is_none(), "{:?}", app.notice);
    }

    #[test]
    fn alt_up_and_alt_down_switch_the_conversation() {
        let mut app = headless();
        seed(&mut app, "c1");
        seed(&mut app, "c2");
        app.selected = 0;
        app.key(KeyCode::Down, KeyModifiers::ALT);
        assert_eq!(app.selected, 1);
        app.key(KeyCode::Up, KeyModifiers::ALT);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn a_destructive_action_waits_for_y_and_any_other_key_cancels_it() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.typed = "notes.md".to_string();
        app.ask(Destructive::Export);
        assert!(
            matches!(&app.overlay, Some(Overlay::Confirm(Destructive::Export, question)) if question.contains("notes.md")),
            "the question names the file it writes"
        );
        app.key(KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(app.overlay.is_none());
        assert_eq!(
            app.typed, "notes.md",
            "a cancel writes nothing and keeps the line"
        );
        assert_eq!(
            app.notice,
            Some(("nothing was changed.".to_string(), false))
        );

        app.ask(Destructive::Rewind);
        assert!(
            app.overlay.is_none(),
            "an unarmed conversation has nothing to rewind"
        );
        assert!(app.notice.as_ref().is_some_and(|(_, failed)| *failed));
    }

    #[test]
    fn esc_stops_a_running_agent_turn_through_the_server() {
        let mut app = headless();
        seed(&mut app, "c1");
        let (_updates, from_driver) = std::sync::mpsc::channel();
        let (written, _to_driver) = std::sync::mpsc::channel();
        app.armed.insert(
            "c1".to_string(),
            ArmedSession {
                session_id: "ses_1".to_string(),
                base_url: "http://127.0.0.1:9".to_string(),
                token: None,
                member: None,
                workspace: "~".to_string(),
                updates: from_driver,
                written,
                reconnecting: None,
            },
        );
        assert!(!app.stop_turn(), "an idle session has no turn to stop");
        app.transcript.phase = whelk_core::projection::SessionPhase::Streaming;

        app.key(KeyCode::Esc, KeyModifiers::NONE);

        assert!(app.aborting.is_some(), "Esc sends the abort to the server");
        assert!(pump(&mut app, |app| app.aborting.is_none(), 10));
        assert!(
            app.notice.as_ref().is_some_and(|(_, failed)| *failed),
            "{:?}",
            app.notice
        );
    }

    #[test]
    fn control_a_with_no_hub_says_why() {
        let mut app = headless();
        seed(&mut app, "c1");

        app.toggle_armed();

        let (sentence, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert!(
            sentence.contains("holds no Whelk Server"),
            "the sentence names the mechanism: {sentence}"
        );
        assert!(app.armed.is_empty());
    }

    #[test]
    fn a_tail_stop_is_appended_as_a_recorded_armed_tail_stopped_event() {
        let mut app = headless();
        seed(&mut app, "c-tail");

        app.record_tail_stop(
            "c-tail",
            whelk_core::session_tail::TailStopReason::HubUnreachable,
        );

        let events = app.record.store.events("c-tail").expect("reads the record");
        assert!(
            events
                .iter()
                .any(|row| row.payload.contains("armed_tail_stopped")),
            "the tail stop lands in the record as a permanent armed_tail_stopped event"
        );
    }

    #[test]
    fn control_a_with_no_conversation_says_so() {
        let mut app = headless();

        app.toggle_armed();

        assert!(app.notice.is_some());
        assert!(app.armed.is_empty());
    }

    #[test]
    fn a_row_with_no_host_is_left_armed_rather_than_cleared() {
        let mut app = headless();
        seed(&mut app, "c1");
        app.record
            .store
            .arm_conversation("c1", "ses_1", "whelk_daemon", "", "~")
            .expect("armed");
        app.resume_armed();

        assert!(
            app.armed.is_empty(),
            "an empty address is not a session to follow, and driving one burns a thread per launch"
        );
        assert_eq!(
            app.record.store.armed_conversations().expect("reads").len(),
            1,
            "a session this build cannot reach is not a session that is over"
        );
    }

    fn parked(app: &mut App) {
        use whelk_core::event::{
            PermissionOption, PermissionOptionId, PermissionOptionKind, PermissionRequest,
            PermissionRequestId, SessionEvent,
        };
        let request = SessionEvent::PermissionRequest(PermissionRequest {
            request_id: PermissionRequestId("req_1".to_string()),
            tool_call_id: None,
            title: "Write to main.rs".to_string(),
            detail: Some("the agent wants to edit a file".to_string()),
            options: vec![
                PermissionOption {
                    id: PermissionOptionId("allow".to_string()),
                    label: "Allow once".to_string(),
                    kind: PermissionOptionKind::Allow,
                },
                PermissionOption {
                    id: PermissionOptionId("reject".to_string()),
                    label: "Refuse".to_string(),
                    kind: PermissionOptionKind::Deny,
                },
            ],
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: Some("/src/whelk".to_string()),
            agent: None,
            reversibility: None,
            anchor: None,
        });
        let payload = serde_json::to_string(&request).expect("encodes");
        app.record
            .store
            .append_batch("c1", 1, &[("permission_request".to_string(), payload)])
            .expect("append");
        app.load_selected();
    }

    #[test]
    fn a_number_key_answers_a_parked_permission() {
        let mut app = headless();
        seed(&mut app, "c1");
        parked(&mut app);
        assert!(
            app.transcript.pending_permission.is_some(),
            "the fold has to see the question before a key can answer it"
        );

        app.key(KeyCode::Char('1'), KeyModifiers::NONE);
        assert_eq!(
            app.typed, "1",
            "a number typed in the message is text, and never an answer"
        );
        assert!(app.answering.is_none() && app.notice.is_none());
        app.typed.clear();

        app.key(KeyCode::Tab, KeyModifiers::NONE);
        assert!(app.approval_focus, "Tab gives the approval the focus");
        app.key(KeyCode::Char('1'), KeyModifiers::NONE);

        assert!(
            app.typed.is_empty(),
            "a number key answers the focused question rather than reaching the composer"
        );
        let (sentence, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert!(
            sentence.contains("workspace on another device"),
            "{sentence}"
        );
    }

    #[test]
    fn a_tap_commits_the_answer_before_the_server_replies_and_blocks_a_second_tap() {
        use std::time::Duration;
        let question = serde_json::json!({
            "type": "permission_request",
            "request_id": "p1",
            "tool_call_id": "t1",
            "title": "Run rm -rf build?",
            "options": [
                { "id": "allow", "label": "Allow", "kind": "allow" },
                { "id": "deny", "label": "Deny", "kind": "deny" }
            ]
        });
        let hub = whelk_server_client::fake::FakeHub::whelk_server(&["qwen3"], vec![question]);
        let mut app = headless();
        let mut server = hub_server_ws(Some("/srv/work"));
        server.base_url = hub.base_url().to_string();
        app.record.store.upsert_server(&server).expect("row");
        open_conversation(&mut app, "c1");
        app.open_arm_form("c1");
        app.confirm_arm();
        assert!(
            pump(&mut app, |app| app.armed.contains_key("c1"), 5),
            "the session arms: {:?}",
            app.notice
        );
        assert!(pump(
            &mut app,
            |app| app.transcript.pending_permission.is_some(),
            5
        ));

        app.answer_permission(0);
        assert_eq!(
            app.responding_option,
            Some(0),
            "the tap commits the choice before the server replies"
        );
        assert!(
            app.answering.is_some(),
            "the answer is in flight, off the draw thread"
        );

        let screen = rendered(&mut app, 100, 24);
        assert!(
            screen.contains("Answering"),
            "the card shows the committed answer and a spinner line: {screen}"
        );

        app.answer_permission(1);
        assert_eq!(
            app.responding_option,
            Some(0),
            "a second tap changes nothing while the first is in flight"
        );

        let answered = hub
            .wait_for(Duration::from_secs(5), |it| {
                it.route().contains("/permissions/")
            })
            .expect("the answer reached the fake");
        assert_eq!(
            answered.json()["option_id"],
            "allow",
            "only the first tap went to the server"
        );
        assert!(pump(&mut app, |app| app.answering.is_none(), 5));
    }

    #[test]
    fn the_waiting_pane_answers_in_place_and_drops_an_item_answered_elsewhere() {
        let mut app = headless();
        seed(&mut app, "c1");
        parked(&mut app);

        app.key(KeyCode::Char('l'), KeyModifiers::CONTROL);
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("Waiting for you"), "{screen}");
        assert!(screen.contains("ANSWER  Write to main.rs"), "{screen}");
        assert!(screen.contains("1 Allow once"), "{screen}");

        app.key(KeyCode::Char('1'), KeyModifiers::NONE);
        let (sentence, failed) = app.notice.clone().expect("a notice");
        assert!(
            failed && sentence.contains("workspace on another device"),
            "the pane answers through the conversation's own path: {sentence}"
        );

        app.record
            .store
            .append_batch(
                "c1",
                2,
                &[(
                    "permission_resolved".to_string(),
                    r#"{"type":"permission_resolved","request_id":"req_1","resolution":"answered_elsewhere"}"#
                        .to_string(),
                )],
            )
            .expect("append");
        app.refresh_waiting();
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("Nothing is waiting"), "{screen}");
    }

    #[test]
    fn a_number_key_is_just_a_character_when_nothing_is_parked() {
        let mut app = headless();
        seed(&mut app, "c1");

        app.key(KeyCode::Char('1'), KeyModifiers::NONE);

        assert_eq!(app.typed, "1");
    }

    #[test]
    fn a_number_with_no_option_behind_it_says_how_many_there_are() {
        let mut app = headless();
        seed(&mut app, "c1");
        parked(&mut app);
        app.key(KeyCode::Tab, KeyModifiers::NONE);

        app.key(KeyCode::Char('9'), KeyModifiers::NONE);

        let (sentence, _) = app.notice.clone().expect("a notice");
        assert!(sentence.contains("2 options"), "{sentence}");
    }

    #[test]
    fn a_hub_that_refuses_a_turn_says_so_after_the_send_returns() {
        let mut app = headless();
        let (sender, receiver) = std::sync::mpsc::channel();
        app.sending = Some(receiver);
        sender
            .send(Err(whelk_server_client::HubStreamEnd::SessionGone {
                said: None,
            }))
            .expect("send");

        app.drain_sending();
        app.drain_commanding();

        let (sentence, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert!(!sentence.is_empty());
        assert!(app.sending.is_none(), "the wait ends when it is answered");
    }

    #[test]
    fn a_send_whose_worker_died_stops_being_waited_on() {
        let mut app = headless();
        let (sender, receiver) = std::sync::mpsc::channel::<
            Result<whelk_server_client::TurnSent, whelk_server_client::HubStreamEnd>,
        >();
        app.sending = Some(receiver);
        drop(sender);

        app.drain_sending();
        app.drain_commanding();

        assert!(app.sending.is_none());
    }

    #[test]
    fn only_a_command_that_acted_takes_the_draft() {
        let mut app = headless();
        let (sender, receiver) = std::sync::mpsc::channel();
        app.commanding = Some(receiver);
        app.typed = "half a thought".to_string();
        sender
            .send(Ok(("this session has spent $0.40.".to_string(), false)))
            .expect("send");

        app.drain_commanding();
        assert_eq!(app.typed, "half a thought", "asking is not acting");

        let (sender, receiver) = std::sync::mpsc::channel();
        app.commanding = Some(receiver);
        sender
            .send(Ok(("armed for 3 iteration(s).".to_string(), true)))
            .expect("send");

        app.drain_commanding();
        assert!(
            app.typed.is_empty(),
            "an armed loop takes the line it came from"
        );
    }

    #[test]
    fn a_refused_command_leaves_the_line_to_retype() {
        let mut app = headless();
        let (sender, receiver) = std::sync::mpsc::channel();
        app.commanding = Some(receiver);
        app.typed = "/loop fix the tests".to_string();
        sender
            .send(Err(whelk_server_client::HubStreamEnd::SessionGone {
                said: None,
            }))
            .expect("send");

        app.drain_commanding();

        let (_, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert_eq!(app.typed, "/loop fix the tests");
        assert!(
            app.commanding.is_none(),
            "the wait ends when it is answered"
        );
    }

    fn assistant_turn(id: &str, text: &str) -> Vec<(String, String, i64)> {
        use whelk_core::event::{
            Channel, MessageDelta, MessageEnd, MessageId, MessageStart, Role, SessionEvent,
            StopReason,
        };
        let json = |event: &SessionEvent| serde_json::to_string(event).expect("event");
        vec![
            (
                "message_start".to_string(),
                json(&SessionEvent::MessageStart(MessageStart {
                    message_id: MessageId(id.to_string()),
                    role: Role::Assistant,
                    model: None,
                    server: None,
                    supersedes: None,
                    access: None,
                })),
                100,
            ),
            (
                "message_delta".to_string(),
                json(&SessionEvent::MessageDelta(MessageDelta {
                    message_id: MessageId(id.to_string()),
                    channel: Channel::Text,
                    text: text.to_string(),
                    output_tokens: None,
                })),
                100,
            ),
            (
                "message_end".to_string(),
                json(&SessionEvent::MessageEnd(MessageEnd {
                    message_id: MessageId(id.to_string()),
                    stop_reason: StopReason::Natural,
                    usage: None,
                })),
                100,
            ),
        ]
    }

    fn seeded_conversation(app: &mut App, id: &str, title: &str, events: &[(String, String, i64)]) {
        app.record
            .store
            .create_conversation_with_events(
                &whelk_record::store::Conversation {
                    id: id.to_string(),
                    title: title.to_string(),
                    created_at: 100,
                    updated_at: 200,
                    pinned: false,
                    server_id: None,
                    model_id: Some("a-model".to_string()),
                    system_prompt: None,
                    reasoning_effort: None,
                    preset_connector_ids: Vec::new(),
                },
                events,
            )
            .expect("seeded");
    }

    fn settle_archive(app: &mut App) {
        for _ in 0..300 {
            let working = app
                .archive_panel()
                .map(|panel| panel.working.is_some())
                .unwrap_or(false);
            if !working {
                return;
            }
            app.drain_archive();
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the archive job never finished");
    }

    #[test]
    fn ctrl_r_opens_the_archive_menu() {
        let mut app = headless();
        app.key(KeyCode::Char('r'), KeyModifiers::CONTROL);
        let Some(Overlay::Archive(panel)) = &app.overlay else {
            panic!("Ctrl-R opens the archive");
        };
        assert_eq!(panel.mode, ArchiveMode::Menu);
    }

    #[test]
    fn an_export_needs_a_passphrase() {
        let mut app = headless();
        app.key(KeyCode::Char('r'), KeyModifiers::CONTROL);
        app.key(KeyCode::Enter, KeyModifiers::NONE);
        app.key(KeyCode::Char('/'), KeyModifiers::NONE);
        app.key(KeyCode::Enter, KeyModifiers::NONE);
        let Some(Overlay::Archive(panel)) = &app.overlay else {
            panic!("still on the archive");
        };
        let (notice, failed) = panel.notice.as_ref().expect("a notice");
        assert!(*failed);
        assert_eq!(notice, whelk_record::archive::PASSPHRASE_REQUIRED);
    }

    #[test]
    fn the_terminal_exports_and_imports_a_record() {
        let directory =
            std::env::temp_dir().join(format!("whelk-tui-archive-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("dir");
        let file = directory.join("record.whelkarchive");
        let _ = std::fs::remove_file(&file);

        let mut source = headless();
        seeded_conversation(&mut source, "c1", "A talk", &assistant_turn("a1", "hello"));

        source.overlay = Some(Overlay::Archive(ArchivePanel {
            mode: ArchiveMode::Export,
            path: file.to_string_lossy().to_string(),
            passphrase: "correct horse".to_string(),
            again: "correct horse".to_string(),
            ..ArchivePanel::new()
        }));
        source.run_archive();
        settle_archive(&mut source);
        let Some(Overlay::Archive(panel)) = &source.overlay else {
            panic!("still on the archive");
        };
        let (notice, failed) = panel.notice.as_ref().expect("a notice");
        assert!(!failed, "export failed: {notice}");
        assert_eq!(notice, whelk_record::archive::EXPORT_DONE);
        assert!(file.is_file(), "the archive was written");

        let mut target = headless();
        target.overlay = Some(Overlay::Archive(ArchivePanel {
            mode: ArchiveMode::Import,
            path: file.to_string_lossy().to_string(),
            passphrase: "correct horse".to_string(),
            ..ArchivePanel::new()
        }));
        target.run_archive();
        settle_archive(&mut target);
        let restored = target.record.store.conversations().expect("list");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].title, "A talk");
        assert_eq!(
            target.conversations.len(),
            1,
            "the on-screen list refreshes after an import"
        );
    }

    #[test]
    fn a_wrong_passphrase_imports_nothing_and_says_so() {
        let directory =
            std::env::temp_dir().join(format!("whelk-tui-archive-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("dir");
        let file = directory.join("wrong.whelkarchive");
        let mut source = headless();
        seeded_conversation(&mut source, "c1", "A talk", &[]);
        let sealed =
            whelk_record::archive::export(&source.record.store, "correct horse", 0).expect("seals");
        std::fs::write(&file, &sealed).expect("write");

        let mut target = headless();
        target.overlay = Some(Overlay::Archive(ArchivePanel {
            mode: ArchiveMode::Import,
            path: file.to_string_lossy().to_string(),
            passphrase: "wrong horse".to_string(),
            ..ArchivePanel::new()
        }));
        target.run_archive();
        settle_archive(&mut target);
        assert!(target
            .record
            .store
            .conversations()
            .expect("list")
            .is_empty());
        let Some(Overlay::Archive(panel)) = &target.overlay else {
            panic!("still on the archive");
        };
        assert!(
            panel.notice.as_ref().expect("a notice").1,
            "it must report a failure"
        );
    }

    #[test]
    fn ctrl_g_lists_the_artifacts_and_exports_one() {
        let mut app = headless();
        seeded_conversation(
            &mut app,
            "c1",
            "A talk",
            &assistant_turn("a1", "Here.\n\n```html\n<title>Tide Table</title>\n```\n"),
        );

        app.key(KeyCode::Char('g'), KeyModifiers::CONTROL);
        let Some(Overlay::Artifacts(panel)) = &app.overlay else {
            panic!("Ctrl-G opens the artifacts");
        };
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(panel.rows[0].title, "Tide Table");

        app.key(KeyCode::Enter, KeyModifiers::NONE);
        let Some(Overlay::Artifacts(panel)) = &app.overlay else {
            panic!("still on the artifacts");
        };
        assert!(panel.exporting);
        assert_eq!(panel.path, "tide-table.html");

        let directory =
            std::env::temp_dir().join(format!("whelk-tui-artifact-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("dir");
        let file = directory.join("out.html");
        if let Some(Overlay::Artifacts(panel)) = &mut app.overlay {
            panel.path = file.to_string_lossy().to_string();
        }
        app.write_artifact();
        let written = std::fs::read_to_string(&file).expect("the artifact was written");
        assert!(written.contains("<title>Tide Table</title>"), "{written}");
        let Some(Overlay::Artifacts(panel)) = &app.overlay else {
            panic!("still on the artifacts");
        };
        assert!(!panel.exporting, "a written file leaves the path prompt");
        assert!(!panel.notice.as_ref().expect("a notice").1);
    }

    fn hub_server() -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: "hub1".to_string(),
            name: "Your server".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: false,
            workspace: Some("/src/whelk".to_string()),
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        }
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
    fn ctrl_s_with_no_hub_says_so() {
        let mut app = headless();
        app.key(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert!(
            app.overlay.is_none(),
            "with no Whelk Server row there is nothing to list"
        );
        assert!(
            app.notice.as_ref().expect("a notice").1,
            "it reports the failure rather than opening an empty panel"
        );
    }

    #[test]
    fn enter_on_a_discovered_session_attaches_it() {
        let mut app = headless();
        app.record.store.upsert_server(&hub_server()).expect("row");
        app.overlay = Some(Overlay::Sessions(SessionsPanel {
            rows: vec![session_row("ses_7")],
            selected: 0,
            loading: None,
            notice: None,
            sharing: None,
            link: None,
        }));

        app.key(KeyCode::Enter, KeyModifiers::NONE);

        assert!(app.overlay.is_none(), "attaching closes the panel");
        assert_eq!(app.armed.len(), 1, "the attached session is now driven");
        let armed = app.record.store.armed_conversations().expect("reads");
        assert_eq!(armed.len(), 1);
        assert_eq!(armed[0].session_id, "ses_7");
        assert!(
            app.conversations
                .iter()
                .any(|it| it.id == armed[0].conversation_id),
            "the hosting conversation is in the list and selected"
        );
    }

    #[test]
    fn the_sessions_panel_draws_the_rows() {
        let mut app = headless();
        app.overlay = Some(Overlay::Sessions(SessionsPanel {
            rows: vec![session_row("ses_7")],
            selected: 0,
            loading: None,
            notice: None,
            sharing: None,
            link: None,
        }));
        let screen = rendered(&mut app, 100, 40);
        assert!(
            screen.contains("Sessions on your server"),
            "the label is the same on every client, and it says server (RD-840): {screen}"
        );
        assert!(screen.contains("/src/whelk"), "{screen}");
        assert!(screen.contains("waiting for you"), "{screen}");
    }

    const WATCHED: [&str; 6] = [
        r#"{"type":"message_start","message_id":"u1","role":"user"}"#,
        r#"{"type":"message_delta","message_id":"u1","channel":"text","text":"What does the record keep?"}"#,
        r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#,
        r#"{"type":"message_start","message_id":"m1","role":"assistant","model":"qwen3-30b"}"#,
        r#"{"type":"message_delta","message_id":"m1","channel":"text","text":"Hello from the owner","output_tokens":12}"#,
        r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Run rm -rf build?","detail":"in ~/Projects/whelk","options":[{"id":"allow","label":"Allow","kind":"allow"},{"id":"deny","label":"Deny","kind":"deny"}],"reversibility":"hard_to_reverse"}"#,
    ];

    fn watching(app: &mut App) {
        app.watching = Some(watch::watching_for_test("flaky test", &WATCHED));
        app.show_watched();
    }

    #[test]
    fn a_watched_session_shows_its_transcript_read_only() {
        let mut app = headless();
        watching(&mut app);
        assert!(
            app.transcript.pending_permission.is_none(),
            "a viewer gets no approval to answer"
        );
        let screen = rendered(&mut app, 100, 40);
        assert!(screen.contains("Hello from the owner"), "{screen}");
        assert!(screen.contains("What does the record keep?"), "{screen}");
        assert!(
            screen.contains("OWNER"),
            "the viewer did not ask it: {screen}"
        );
        assert!(!screen.contains("YOU"), "{screen}");
        assert!(screen.contains("Watching"), "{screen}");
        assert!(screen.contains(watch::READ_ONLY_SENTENCE), "{screen}");
        assert!(
            screen.contains("the owner has an approval to answer"),
            "{screen}"
        );
    }

    #[test]
    fn a_viewer_cannot_send_or_answer() {
        let mut app = headless();
        watching(&mut app);
        app.typed = "please delete everything".to_string();
        app.submit();
        assert!(app.sending.is_none(), "nothing is sent");
        assert!(
            app.notice
                .as_ref()
                .expect("a notice")
                .0
                .contains("Read-only"),
            "the viewer is told why"
        );
        app.answer_permission(0);
        assert!(
            app.answering.is_none(),
            "no approval answer leaves the viewer"
        );
        app.load_selected();
        assert!(
            app.transcript
                .messages
                .iter()
                .any(|message| message.id.0 == "m1"),
            "a reload keeps the watched transcript"
        );
    }

    #[test]
    fn esc_or_watch_alone_stops_watching() {
        let mut app = headless();
        watching(&mut app);
        assert!(app.stop_turn(), "Esc is taken by the watch");
        assert!(app.watching.is_none());
        assert!(app.transcript.messages.is_empty(), "the own record is back");

        watching(&mut app);
        app.typed = "/watch".to_string();
        app.submit();
        assert!(app.watching.is_none());
    }

    #[test]
    fn a_link_that_is_not_a_watch_link_says_so() {
        let mut app = headless();
        app.typed = "/watch https://example.invalid".to_string();
        app.submit();
        assert!(app.watching.is_none());
        let (notice, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert!(notice.contains("whelk://watch"), "{notice}");
    }

    #[test]
    fn a_link_for_a_server_this_device_lacks_says_so() {
        let mut app = headless();
        let link = whelk_server_client::encode_watch_link(whelk_server_client::WatchLink {
            url: "http://127.0.0.1:9".to_string(),
            share: "shr_abc".to_string(),
            title: None,
        });
        app.typed = format!("/watch {link}");
        app.submit();
        for _ in 0..200 {
            if app.watching.is_none() {
                break;
            }
            app.drain_watch();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.watching.is_none());
        let (notice, failed) = app.notice.clone().expect("a notice");
        assert!(failed);
        assert!(notice.contains("have not added"), "{notice}");
    }

    #[test]
    fn sharing_a_session_marks_the_row_and_shows_the_link() {
        let mut app = headless();
        app.overlay = Some(Overlay::Sessions(SessionsPanel {
            rows: vec![session_row("ses_7")],
            selected: 0,
            loading: None,
            notice: None,
            sharing: Some(watch::share_answer_for_test(
                "ses_7",
                Some("whelk://watch?blob=abc"),
            )),
            link: None,
        }));
        assert!(app.drain_sharing());
        let screen = rendered(&mut app, 140, 40);
        assert!(screen.contains("shared"), "{screen}");
        assert!(screen.contains("whelk://watch?blob=abc"), "{screen}");
        assert!(screen.contains("Copied the read-only link"), "{screen}");

        if let Some(Overlay::Sessions(panel)) = &mut app.overlay {
            panel.sharing = Some(watch::share_answer_for_test("ses_7", None));
        }
        assert!(app.drain_sharing());
        let Some(Overlay::Sessions(panel)) = &app.overlay else {
            panic!("the panel stays open");
        };
        assert!(!panel.rows[0].shared);
        assert!(panel.link.is_none());
    }

    #[test]
    fn the_about_panel_states_the_licenses_and_its_own_version() {
        let mut app = headless();
        app.key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        let screen = rendered(&mut app, 120, 200);
        assert!(
            screen.contains(&format!(
                "Whelk terminal client {}",
                env!("CARGO_PKG_VERSION")
            )),
            "{screen}"
        );
        let flat = screen
            .replace('│', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(flat.contains("Business Source License 1.1"), "{screen}");
    }

    #[test]
    fn the_about_panel_wears_the_trust_mark() {
        let mut app = headless();
        app.key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        let screen = rendered(&mut app, 100, 40);
        assert!(screen.contains("Private by Whelk"), "{screen}");
    }

    #[test]
    fn ctrl_w_names_the_platform_gaps() {
        let mut app = headless();
        app.key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert!(matches!(app.overlay, Some(Overlay::About { .. })));
        let screen = rendered(&mut app, 100, 40);
        for gap in ["Wake push", "On-device model tier"] {
            assert!(
                screen.contains(gap),
                "the About panel names {gap}:\n{screen}"
            );
        }
    }

    #[test]
    fn ctrl_w_says_the_tuck_icon_is_not_offered_here() {
        let mut app = headless();
        app.key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        let screen = rendered(&mut app, 200, 80);
        assert!(
            screen.contains(whelk_core::platform::APP_ICON_TITLE),
            "the About panel names the app icon gap:\n{screen}"
        );
        assert!(screen.contains("the mark stays here"), "{screen}");
    }

    #[test]
    fn ctrl_w_says_a_whelk_link_opens_nothing_here() {
        let mut app = headless();
        app.key(KeyCode::Char('w'), KeyModifiers::CONTROL);
        let screen = rendered(&mut app, 200, 80);
        assert!(
            screen.contains(whelk_core::platform::TERMINAL_LINKS.title),
            "the About panel names the link gap:\n{screen}"
        );
    }

    #[test]
    fn a_title_becomes_a_safe_filename() {
        assert_eq!(artifact_filename("Tide Table"), "tide-table.html");
        assert_eq!(artifact_filename("  A/B: report!  "), "a-b-report.html");
        assert_eq!(artifact_filename("日本語"), "whelk-artifact.html");
    }

    #[test]
    fn the_palette_lists_cross_device_sync() {
        let app = headless();
        let has_sync = app
            .palette_entries("sync")
            .iter()
            .any(|(_, _, action)| matches!(action, PaletteAction::Sync));
        assert!(has_sync, "the palette offers cross-device sync");
    }

    #[test]
    fn the_sync_panel_draws_off_and_closes() {
        let mut app = headless();
        app.overlay = Some(Overlay::Sync(SyncPanel {
            enabled: false,
            device: None,
            syncing: None,
            notice: None,
        }));
        let screen = rendered(&mut app, 100, 24);
        assert!(
            screen.contains("Cross-device sync"),
            "the panel is titled:\n{screen}"
        );
        assert!(
            screen.contains("turn sync on"),
            "an off device is offered a way to turn sync on:\n{screen}"
        );
        assert!(
            screen.contains("link a device"),
            "the panel offers to link a device:\n{screen}"
        );
        app.toggle_sync();
        assert!(app.overlay.is_none(), "toggling closes the open panel");
    }

    #[test]
    fn the_sync_panel_says_it_needs_a_server_with_none() {
        let mut app = headless();
        app.overlay = Some(Overlay::Sync(SyncPanel {
            enabled: false,
            device: None,
            syncing: None,
            notice: None,
        }));
        let screen = rendered(&mut app, 100, 30);
        assert!(
            screen.contains("needs a Whelk Server"),
            "with no server the panel says sync needs one:\n{screen}"
        );
    }

    #[test]
    fn the_receive_screen_holds_across_a_background_tick() {
        let mut app = headless();
        let mut form = LinkForm::choosing();
        form.role = LinkRole::Joiner;
        form.typed_id = "AB12CD".to_string();
        app.overlay = Some(Overlay::LinkDevice(Box::new(form)));
        app.notice = Some(("A background event arrived.".to_string(), false));
        for _ in 0..3 {
            app.drain_workers();
        }
        match &app.overlay {
            Some(Overlay::LinkDevice(form)) => {
                assert!(
                    matches!(form.role, LinkRole::Joiner),
                    "still on the receive screen"
                );
                assert_eq!(form.typed_id, "AB12CD", "the typed code is kept");
            }
            _ => panic!("the receive screen must stay open across a background tick"),
        }
        let screen = rendered(&mut app, 100, 24);
        assert!(
            screen.contains("AB12CD"),
            "the receive screen still shows the typed code:\n{screen}"
        );
    }

    #[test]
    fn the_sync_panel_draws_on_with_a_device() {
        let mut app = headless();
        app.overlay = Some(Overlay::Sync(SyncPanel {
            enabled: true,
            device: Some("Zt7aQ".repeat(6)),
            syncing: None,
            notice: None,
        }));
        let screen = rendered(&mut app, 100, 24);
        assert!(
            screen.contains("sync now"),
            "an enabled device is offered a sync:\n{screen}"
        );
        assert!(
            screen.contains("THIS DEVICE"),
            "the device is named:\n{screen}"
        );
    }

    #[test]
    fn the_link_qr_is_a_square_of_half_block_rows() {
        let lines = link_qr_lines("AB12CD");
        assert!(!lines.is_empty(), "an id makes a QR");
        let widths: Vec<usize> = lines.iter().map(|line| line.width()).collect();
        assert!(widths.windows(2).all(|pair| pair[0] == pair[1]));
        assert!(lines.len() * 2 + 2 >= widths[0] - 2);
    }

    #[test]
    fn the_joiner_screen_says_a_terminal_pastes_the_id() {
        let mut app = headless();
        let mut form = LinkForm::choosing();
        form.role = LinkRole::Joiner;
        app.overlay = Some(Overlay::LinkDevice(Box::new(form)));
        let screen = rendered(&mut app, 100, 24);
        assert!(
            screen.contains("no camera"),
            "the terminal states the platform limit:\n{screen}"
        );
    }

    #[test]
    fn the_link_panel_lists_both_roles_and_arrows_move() {
        let mut app = headless();
        app.open_link_device();
        let screen = rendered(&mut app, 100, 24);
        assert!(screen.contains("Show a code"), "holder choice:\n{screen}");
        assert!(screen.contains("Enter a code"), "joiner choice:\n{screen}");
        app.link_device_key(KeyCode::Down);
        let choice = match &app.overlay {
            Some(Overlay::LinkDevice(form)) => form.choice,
            _ => panic!("still the link panel"),
        };
        assert_eq!(choice, 1, "Down moves to the joiner choice");
    }

    #[test]
    fn choosing_the_joiner_asks_for_a_link_id() {
        let mut app = headless();
        app.open_link_device();
        app.link_device_key(KeyCode::Down);
        app.link_device_key(KeyCode::Enter);
        app.link_device_key(KeyCode::Char('L'));
        app.link_device_key(KeyCode::Char('7'));
        let typed = match &app.overlay {
            Some(Overlay::LinkDevice(form)) => form.typed_id.clone(),
            _ => panic!("still the link panel"),
        };
        assert_eq!(typed, "L7", "the joiner types the link id");
    }

    #[test]
    fn a_six_digit_code_reads_in_two_groups() {
        assert_eq!(spaced_code("482915"), "4 8 2  9 1 5");
    }

    #[test]
    fn a_device_key_shows_as_a_short_head() {
        let long = "a".repeat(40);
        let shown = short_key(&long);
        assert!(shown.ends_with('\u{2026}'), "a long key is cut: {shown}");
        assert!(shown.chars().count() <= 17, "the head is short: {shown}");
        assert_eq!(short_key("abc"), "abc", "a short key is shown whole");
    }

    #[test]
    fn bytes_become_lower_hex() {
        assert_eq!(bytes_to_hex(&[0x00, 0x0f, 0xa1, 0xff]), "000fa1ff");
    }

    #[test]
    fn a_failed_sync_reads_as_a_sentence_with_no_company_voice() {
        let sentence = fold_sentence(whelk_sync_fold::FoldError::Sync(
            whelk_server_client::sync::SyncError::KeyInvalid,
        ));
        assert!(!sentence.is_empty());
        assert!(!sentence.contains('\u{2014}'), "no em dash: {sentence}");
        assert!(
            !sentence.to_lowercase().contains(" we "),
            "no we: {sentence}"
        );
    }

    #[test]
    fn a_failed_link_reads_as_a_sentence() {
        for error in [
            whelk_sync_fold::link::LinkError::Crypto,
            whelk_sync_fold::link::LinkError::OutOfOrder,
            whelk_sync_fold::link::LinkError::TimedOut,
        ] {
            let sentence = link_sentence(error);
            assert!(!sentence.is_empty());
            assert!(!sentence.contains('\u{2014}'), "no em dash: {sentence}");
        }
    }

    #[test]
    fn a_route_failure_offers_retry_later_and_the_next_route_with_a_recap() {
        let mut app = headless();
        for (id, name, kind) in [
            ("hub", "Home server", "whelk_daemon"),
            ("runtime", "Studio", "openai_compat"),
        ] {
            app.record
                .store
                .upsert_server(&whelk_record::store::Server {
                    id: id.to_string(),
                    name: name.to_string(),
                    base_url: "http://127.0.0.1:9".to_string(),
                    kind: kind.to_string(),
                    dialect: "generic".to_string(),
                    default_model: Some("m".to_string()),
                    has_api_key: false,
                    workspace: None,
                    cached_models_json: None,
                    shared_from: None,
                    created_at: 1,
                })
                .expect("stores the server");
        }
        app.transcript.turn_error = Some(whelk_core::event::SessionError {
            code: whelk_core::event::ErrorCode::RateLimited,
            message: "Rate limited.".to_string(),
            underlying: None,
            message_id: None,
            retry_after: Some(now_ms() / 1000 + 600),
            message_key: Some(whelk_core::event::ErrorReason::RateLimitedUntil),
            message_args: None,
        });
        let lines: String = turn_error_lines(&app)
            .iter()
            .map(|line| line.to_string() + "\n")
            .collect();
        assert!(
            lines.contains("Retry later, sends it again in 10 min"),
            "{lines}"
        );
        assert!(
            lines.contains("Continue on another route, sends it to Studio with a recap"),
            "{lines}"
        );
    }

    #[test]
    fn a_written_document_shows_a_card_and_opens_in_the_documents_panel() {
        let mut app = headless();
        let call: whelk_core::projection::ToolCallView =
            serde_json::from_value(serde_json::json!({
                "id": "t1", "name": "document_write", "status": "completed",
                "arguments": r##"{"title":"Plan","markdown":"# One"}"##,
                "result": null, "source": null,
            }))
            .expect("a tool call view");
        app.transcript.messages = vec![whelk_core::projection::TranscriptMessage {
            id: whelk_core::event::MessageId("a1".to_string()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            segments: vec![Segment::ToolCall(call)],
            stop_reason: None,
            usage: None,
            error: None,
            started_at_ms: None,
            mentions: Vec::new(),
            first_delta_at_ms: None,
            ended_at_ms: None,
            output_tokens: None,
        }];
        let out = rendered(&mut app, 100, 40);
        assert!(out.contains("Document: Plan"), "{out}");
        app.toggle_documents();
        let panel = rendered(&mut app, 100, 40);
        assert!(panel.contains("Documents"), "{panel}");
    }

    #[test]
    fn a_person_ticks_a_board_item_and_the_next_work_turn_hears_of_it() {
        let mut app = headless();
        let project = whelk_record::store::Project {
            id: "p1".to_string(),
            name: "Launch".to_string(),
            system_prompt: String::new(),
            created_at: 1,
            workspace: None,
        };
        app.record
            .store
            .upsert_project(&project)
            .expect("stores the project");
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "Work".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        app.record
            .store
            .create_conversation_in_project(&conversation, "p1")
            .expect("stores the conversation");
        let args = serde_json::json!({"card": "steps", "kind": "checklist", "title": "Steps",
            "items": ["Write docs"]})
        .to_string();
        for event in [
            serde_json::json!({"type": "tool_call_start", "tool_call_id": "t1", "message_id": "a1",
                "name": "card_pin"}),
            serde_json::json!({"type": "tool_call_update", "tool_call_id": "t1",
                "arguments_fragment": args}),
            serde_json::json!({"type": "tool_call_end", "tool_call_id": "t1", "status": "completed"}),
        ] {
            let tag = event["type"].as_str().unwrap().to_string();
            app.record
                .store
                .append("c1", &tag, 1, &event.to_string())
                .expect("appends");
        }
        app.conversations = app.record.conversations().expect("reads");
        app.selected = app
            .conversations
            .iter()
            .position(|it| it.id == "c1")
            .unwrap();
        app.toggle_board();
        assert!(rendered(&mut app, 100, 30).contains("[ ] Write docs"));
        app.board_key(KeyCode::Char(' '));
        assert!(rendered(&mut app, 100, 30).contains("[x] Write docs"));
        let note = whelk_record::archive::board_note(&app.record.store, "c1").expect("a note");
        assert!(note.contains("ticked \"Write docs\""), "{note}");
    }
}
